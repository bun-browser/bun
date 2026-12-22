#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
use bun_browser::{network::Route, service::NativeClient};
use bun_core::settings::{DohProvider, NetworkSettings};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn explicit_network_routes_do_not_need_a_public_service() {
    let direct = Route::new(&NetworkSettings::default()).unwrap();
    assert_eq!(direct.port(), None);
    let tor = Route::new(&NetworkSettings {
        tor_enabled: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(tor.port(), Some(9050));
    let route = Route::new(&NetworkSettings {
        doh_enabled: true,
        doh_strict: true,
        doh_provider: DohProvider::Custom,
        doh_url: "https://127.0.0.1:1/dns-query".into(),
        ..Default::default()
    })
    .unwrap();
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = local.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut client, _) = local.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let size = client.read(&mut buf).await.unwrap();
        assert!(buf[..size].starts_with(b"GET /file HTTP/1.1"));
        client
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nokay")
            .await
            .unwrap();
    });
    let client = NativeClient::routed(route.port()).unwrap();
    assert!(client
        .fetch(&format!("http://localhost:{}/file", addr.port()), 32)
        .await
        .is_err());
    assert_eq!(
        client
            .fetch(&format!("http://{addr}/file"), 32)
            .await
            .unwrap(),
        b"okay"
    );
    task.await.unwrap();
}
