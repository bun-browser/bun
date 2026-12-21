use super::{BrowserTools, Commands};
use axum::{
    extract::Request,
    http::{header, StatusCode},
    middleware::{self, Next},
    response::Response,
    Router,
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};
use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
};
use tokio::net::TcpListener;

/// Bind before opening the window, so a busy port is a launch error.
pub struct HttpServer {
    listener: TcpListener,
    router: Router,
}

impl HttpServer {
    pub async fn bind(port: u16, commands: Commands) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
        let port = listener.local_addr()?.port();
        let hosts = Arc::new([format!("127.0.0.1:{port}"), format!("localhost:{port}")]);
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(true)
            .with_json_response(false)
            .with_max_request_body_bytes(512 * 1024)
            .with_allowed_hosts(["127.0.0.1", "localhost"])
            .enforce_origin_validation();
        let service = StreamableHttpService::new(
            move || Ok(BrowserTools::new(commands.clone())),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        // MCP controls a live browser, including arbitrary script execution.
        // Accept native clients only, even when a website runs on localhost.
        let router = Router::new()
            .route_service("/mcp", service)
            .layer(middleware::from_fn(move |request: Request, next: Next| {
                let hosts = hosts.clone();
                async move {
                    let headers = request.headers();
                    let allowed = headers.get_all(header::HOST).iter().count() == 1
                        && headers
                            .get(header::HOST)
                            .and_then(|h| h.to_str().ok())
                            .is_some_and(|h| hosts.iter().any(|a| a.eq_ignore_ascii_case(h)))
                        && !headers.contains_key(header::ORIGIN)
                        && !headers.contains_key("sec-fetch-site");
                    if !allowed {
                        return Err(StatusCode::FORBIDDEN);
                    }
                    Ok::<Response, StatusCode>(next.run(request).await)
                }
            }));
        Ok(Self { listener, router })
    }

    pub fn address(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub async fn run(self) -> io::Result<()> {
        axum::serve(self.listener, self.router).await
    }
}
