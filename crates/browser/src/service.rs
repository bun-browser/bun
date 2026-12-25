//! In-process replacement for the site's counter Worker. The loopback server
//! serves a fixed set of resources and cannot fetch URLs or read profile data.
use crate::profile::Profile;
use anyhow::{ensure, Result};
use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use bun_automation::web_url;
use reqwest::{redirect::Policy, Client};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::{net::Ipv4Addr, path::PathBuf, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinHandle};

pub struct LocalService {
    origin: String,
    task: Option<JoinHandle<()>>,
}

#[derive(Clone)]
struct Counter {
    path: PathBuf,
    capacity: Arc<Semaphore>,
}

impl LocalService {
    pub async fn start(profile: &Profile) -> Result<Self> {
        if profile.is_isolated() {
            return Ok(Self {
                origin: "Disabled".into(),
                task: None,
            });
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let endpoint = listener.local_addr()?.to_string();
        let origin = format!("http://{endpoint}");
        let expected = Arc::new((endpoint, origin.clone()));
        let app = Router::new()
            .route("/api/hit", post(counter))
            .route("/api/visits", get(counter))
            .route(
                "/.well-known/security.txt",
                get(|| async {
                    "Contact: https://github.com/bun-browser/bun/security/advisories/new\n\
                 Expires: 2027-12-31T23:59:59.000Z\nPreferred-Languages: ru, en\n"
                }),
            )
            .route(
                "/assets/bun-icon.png",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "image/png")],
                        include_bytes!("../../../assets/bun-icon.png").as_slice(),
                    )
                }),
            )
            .route(
                "/assets/bun-logo.png",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "image/png")],
                        include_bytes!("../../../assets/bun-logo.png").as_slice(),
                    )
                }),
            )
            .with_state(Counter {
                path: profile.path(),
                capacity: Arc::new(Semaphore::new(1)),
            })
            .layer(middleware::from_fn(move |request: Request, next: Next| {
                let expected = expected.clone();
                async move {
                    let headers = request.headers();
                    let own_origin = headers
                        .get(header::ORIGIN)
                        .is_some_and(|o| o == expected.1.as_str());
                    let own_site = headers
                        .get("sec-fetch-site")
                        .is_some_and(|s| s == "same-origin");
                    let read = *request.method() != Method::POST;
                    let allowed = headers.get_all(header::HOST).iter().count() == 1
                        && headers
                            .get(header::HOST)
                            .is_some_and(|h| h == expected.0.as_str())
                        && (!headers.contains_key(header::ORIGIN) || own_origin)
                        && (!headers.contains_key("sec-fetch-site")
                            || own_site
                            || (read && headers["sec-fetch-site"] == "none"))
                        && (read || own_site || own_origin);
                    let static_file = !request.uri().path().starts_with("/api/");
                    let mut response = if allowed {
                        next.run(request).await
                    } else {
                        (StatusCode::FORBIDDEN, Json(json!({"error":"forbidden"}))).into_response()
                    };
                    let headers = response.headers_mut();
                    headers.insert(
                        header::X_CONTENT_TYPE_OPTIONS,
                        HeaderValue::from_static("nosniff"),
                    );
                    headers.insert(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static(if static_file {
                            "public, max-age=3600"
                        } else {
                            "no-store"
                        }),
                    );
                    response
                }
            }));
        let task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("Bun local service: {e}");
            }
        });
        Ok(Self {
            origin,
            task: Some(task),
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }
}

impl Drop for LocalService {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

async fn counter(State(state): State<Counter>, method: Method) -> Response {
    let Ok(permit) = state.capacity.acquire_owned().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let result = tokio::task::spawn_blocking(move || -> rusqlite::Result<i64> {
        let _permit = permit;
        // Do not retain open handles in the network task after a private
        // window closes. A request can never recreate a deleted profile.
        let db = Connection::open_with_flags(state.path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let query = if method == Method::POST {
            "UPDATE counters SET value=value+1 WHERE name='visits' RETURNING value"
        } else {
            "SELECT value FROM counters WHERE name='visits'"
        };
        db.query_row(query, [], |row| row.get(0))
    })
    .await;
    match result {
        Ok(Ok(visits)) => Json(json!({"visits":visits})).into_response(),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"unavailable"})),
        )
            .into_response(),
    }
}

/// Used by trusted Rust actions, such as manually updating a filter list.
/// It has no page cookies and does not expose a CORS proxy on the listener.
#[derive(Clone)]
pub struct NativeClient(Client);

impl NativeClient {
    pub fn direct() -> Result<Self> {
        Self::routed(None)
    }

    pub fn routed(proxy: Option<u16>) -> Result<Self> {
        Self::build(proxy, false)
    }

    pub(crate) fn updates(proxy: Option<u16>) -> Result<Self> {
        Self::build(proxy, true)
    }

    fn build(proxy: Option<u16>, updates: bool) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .referer(false)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(Policy::custom(move |attempt| {
                if attempt.previous().len() >= 5
                    || (updates
                        && !matches!(
                            attempt.url().host_str(),
                            Some(
                                "github.com"
                                    | "release-assets.githubusercontent.com"
                                    | "objects.githubusercontent.com"
                                    | "github-releases.githubusercontent.com"
                            )
                        ))
                    || web_url(attempt.url().as_str()).is_err()
                    || (attempt
                        .previous()
                        .last()
                        .is_some_and(|url| url.scheme() == "https")
                        && attempt.url().scheme() != "https")
                {
                    attempt.error("unsafe or excessive redirects")
                } else {
                    attempt.follow()
                }
            }));
        let client = match proxy {
            Some(port) => client.proxy(reqwest::Proxy::all(format!("socks5h://127.0.0.1:{port}"))?),
            None => client,
        };
        let client = if updates {
            client.user_agent("Bun-Browser").https_only(true)
        } else {
            client
        };
        Ok(Self(client.build()?))
    }

    pub(crate) async fn request(&self, location: &str) -> Result<reqwest::Response> {
        let response = self
            .0
            .get(web_url(location)?)
            .send()
            .await?
            .error_for_status()?;
        ensure!(
            response.status().is_success(),
            "unexpected HTTP status: {}",
            response.status()
        );
        Ok(response)
    }

    pub async fn fetch(&self, location: &str, limit: usize) -> Result<Vec<u8>> {
        let mut response = self.request(location).await?;
        ensure!(
            response.content_length().is_none_or(|n| n <= limit as u64),
            "response is too large"
        );
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(chunk.len() <= limit - data.len(), "response is too large");
            data.extend_from_slice(&chunk);
        }
        Ok(data)
    }
}
