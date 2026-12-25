//! Single-user Bun sync endpoint. Only opaque encrypted objects cross this
//! boundary. Bind to loopback behind an HTTPS reverse proxy or to a LAN IP.
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{path::PathBuf, sync::Arc};

fn valid(object: &str) -> bool {
    object.len() == 64 && object.bytes().all(|b| b.is_ascii_hexdigit())
}

fn etag(data: &[u8]) -> String {
    use ring::digest::{digest, SHA256};
    format!(
        "\"{}\"",
        bun_transfer::to_hex(digest(&SHA256, data).as_ref())
    )
}

type Store = Arc<PathBuf>;

async fn read(State(file): State<Store>, Path(object): Path<String>) -> Response {
    if !valid(&object) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let result = tokio::task::spawn_blocking(move || -> rusqlite::Result<Option<Vec<u8>>> {
        let db = Connection::open(file.as_ref())?;
        db.query_row("SELECT data FROM objects WHERE id=?1", [object], |r| {
            r.get(0)
        })
        .optional()
    })
    .await;
    match result {
        Ok(Ok(Some(data))) => (
            [
                (header::ETAG, etag(&data)),
                (header::CACHE_CONTROL, "no-store".into()),
            ],
            data,
        )
            .into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn write(
    State(file): State<Store>,
    Path(object): Path<String>,
    headers: HeaderMap,
    data: Bytes,
) -> StatusCode {
    if !valid(&object) || data.len() < 40 {
        return StatusCode::BAD_REQUEST;
    }
    let result = tokio::task::spawn_blocking(move || -> rusqlite::Result<StatusCode> {
        let mut db = Connection::open(file.as_ref())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: Option<String> = tx
            .query_row("SELECT etag FROM objects WHERE id=?1", [&object], |r| {
                r.get(0)
            })
            .optional()?;
        let accepted = match current {
            None => headers.get(header::IF_NONE_MATCH).is_some_and(|v| v == "*"),
            Some(tag) => headers
                .get(header::IF_MATCH)
                .is_some_and(|v| v == tag.as_str()),
        };
        if !accepted {
            return Ok(StatusCode::PRECONDITION_FAILED);
        }
        tx.execute(
            "INSERT OR REPLACE INTO objects VALUES(?1,?2,?3)",
            params![object, etag(&data), data.as_ref()],
        )?;
        tx.commit()?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await;
    result
        .ok()
        .and_then(Result::ok)
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

fn router(path: PathBuf) -> anyhow::Result<Router> {
    let db = Connection::open(&path)?;
    db.execute_batch("PRAGMA max_page_count=65536;
        CREATE TABLE IF NOT EXISTS objects(id TEXT PRIMARY KEY,etag TEXT NOT NULL,data BLOB NOT NULL);")?;
    Ok(Router::new()
        .route("/v1/{id}", get(read).put(write))
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        .with_state(Arc::new(path)))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let address = std::env::var("BUN_SYNC_LISTEN").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let listener = tokio::net::TcpListener::bind(address).await?;
    axum::serve(listener, router("bun-sync.sqlite3".into())?).await?;
    Ok(())
}

#[tokio::test]
async fn updates_reject_missing_or_stale_preconditions() {
    let dir = tempfile::tempdir().unwrap();
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/{}",
        socket.local_addr().unwrap(),
        "a".repeat(64)
    );
    let app = router(dir.path().join("relay.db")).unwrap();
    let server = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for status in [StatusCode::NO_CONTENT, StatusCode::PRECONDITION_FAILED] {
        assert_eq!(
            client
                .put(&url)
                .header(header::IF_NONE_MATCH, "*")
                .body(vec![42; 64])
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
    }
    let response = client.get(&url).send().await.unwrap();
    let tag = response.headers()[header::ETAG].clone();
    assert_eq!(response.bytes().await.unwrap().as_ref(), &[42; 64]);
    for status in [StatusCode::NO_CONTENT, StatusCode::PRECONDITION_FAILED] {
        assert_eq!(
            client
                .put(&url)
                .header(header::IF_MATCH, tag.clone())
                .body(vec![43; 64])
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
    }
    server.abort();
}
