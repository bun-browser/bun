//! Network choices are fixed for the lifetime of a WebView environment.
//! A local SOCKS5 listener lets the system engine delegate DNS to the same
//! resolver as native downloads. No listener or resolver on a direct profile.
use anyhow::{bail, ensure, Context, Result};
use bun_core::settings::{DohProvider, NetworkSettings};
use dns_parser::{Packet, QueryType, RData, ResponseCode};
mod tor;
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinHandle,
    time::timeout,
};

pub struct Route {
    pub settings: NetworkSettings,
    port: Option<u16>,
    task: Option<JoinHandle<()>>,
    pub(crate) tor_status: Option<tokio::sync::watch::Receiver<tor::Status>>,
}

impl Drop for Route {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Route {
    pub(crate) fn for_profile(settings: &NetworkSettings, root: &std::path::Path) -> Result<Self> {
        let mut route = Self::new(settings)?;
        if settings.tor_enabled {
            if let Some(dir) = std::env::var_os("BUN_TOR_DIR") {
                let (port, status, task) = tor::relay(tor::helper(dir.as_ref(), root))?;
                route.port = Some(port);
                route.tor_status = Some(status);
                route.task = Some(task);
            }
        }
        Ok(route)
    }

    pub fn new(settings: &NetworkSettings) -> Result<Self> {
        let mut route = Self {
            settings: settings.clone(),
            port: None,
            task: None,
            tor_status: None,
        };
        if !settings.tor_enabled && !settings.doh_enabled {
            return Ok(route);
        }
        if settings.tor_enabled {
            // Hostnames go directly to the user's local Tor daemon. No
            // direct fallback, public proxy or automatic bundle download.
            route.port = Some(9050);
            return Ok(route);
        }
        let resolver = Arc::new(Resolver::new(settings)?);
        let socket = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        route.port = Some(socket.local_addr()?.port());
        let incoming = TcpListener::from_std(socket)?;
        route.task = Some(tokio::spawn(async move {
            let slots = Arc::new(Semaphore::new(128));
            while let Ok((mut client, _)) = incoming.accept().await {
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let resolver = resolver.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    match timeout(Duration::from_secs(20), handshake(&mut client, &resolver)).await
                    {
                        Ok(Ok(mut peer)) => {
                            if client
                                .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                                .await
                                .is_ok()
                            {
                                let _ = tokio::io::copy_bidirectional(&mut client, &mut peer).await;
                            }
                        }
                        _ => {
                            let _ = client.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                        }
                    }
                });
            }
        }));
        Ok(route)
    }
    pub fn port(&self) -> Option<u16> {
        self.port
    }
}

async fn handshake(client: &mut TcpStream, resolver: &Resolver) -> Result<TcpStream> {
    ensure!(client.read_u8().await? == 5, "SOCKS5 required");
    let mut methods = vec![0; client.read_u8().await? as usize];
    client.read_exact(&mut methods).await?;
    ensure!(methods.contains(&0), "unsupported method");
    client.write_all(&[5, 0]).await?;
    let mut head = [0; 4];
    client.read_exact(&mut head).await?;
    ensure!(head[..3] == [5, 1, 0], "only CONNECT is supported");
    let host = match head[3] {
        1 => Ipv4Addr::from(client.read_u32().await?).to_string(),
        4 => Ipv6Addr::from(client.read_u128().await?).to_string(),
        3 => {
            let mut domain = vec![0; client.read_u8().await? as usize];
            client.read_exact(&mut domain).await?;
            String::from_utf8(domain)?
        }
        _ => bail!("unsupported address"),
    };
    let port = client.read_u16().await?;
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(TcpStream::connect(SocketAddr::new(ip, port)).await?);
    }
    let host = host.trim_end_matches('.');
    ensure!(
        host.len() <= 253
            && host.split('.').all(|part| (1..=63).contains(&part.len())
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')),
        "invalid domain"
    );
    let (a, aaaa) = tokio::join!(
        resolver.lookup(host, QueryType::A),
        resolver.lookup(host, QueryType::AAAA)
    );
    let addrs: Vec<_> = a
        .into_iter()
        .chain(aaaa)
        .flatten()
        .map(|ip| SocketAddr::new(ip, port))
        .collect();
    if addrs.is_empty() {
        ensure!(!resolver.strict, "no DoH answer");
        return Ok(TcpStream::connect((host, port)).await?);
    }
    Ok(TcpStream::connect(addrs.as_slice()).await?)
}

struct Resolver {
    client: reqwest::Client,
    endpoint: String,
    strict: bool,
}

impl Resolver {
    fn new(s: &NetworkSettings) -> Result<Self> {
        let endpoint = match s.doh_provider {
            DohProvider::Quad9 => "https://9.9.9.9/dns-query",
            DohProvider::Cloudflare => "https://1.1.1.1/dns-query",
            DohProvider::Google => "https://dns.google/dns-query",
            DohProvider::Custom => &s.doh_url,
        };
        ensure!(endpoint.starts_with("https://"), "DoH requires HTTPS");
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()?;
        Ok(Self {
            client,
            endpoint: bun_automation::web_url(endpoint)?,
            strict: s.doh_strict,
        })
    }

    async fn lookup(&self, host: &str, kind: QueryType) -> Result<Vec<IpAddr>> {
        let mut body = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in host.split('.') {
            body.push(label.len() as u8);
            body.extend_from_slice(label.as_bytes());
        }
        body.push(0);
        body.extend_from_slice(&(kind as u16).to_be_bytes());
        body.extend_from_slice(&[0, 1]);
        let mut response = self
            .client
            .post(&self.endpoint)
            .header("Accept", "application/dns-message")
            .header("Content-Type", "application/dns-message")
            .body(body)
            .send()
            .await?
            .error_for_status()?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(data.len() + chunk.len() <= 65535, "oversized DNS response");
            data.extend_from_slice(&chunk);
        }
        answers(&data, host, kind)
    }
}

fn answers(data: &[u8], host: &str, kind: QueryType) -> Result<Vec<IpAddr>> {
    let packet = Packet::parse(data).context("invalid DNS packet")?;
    ensure!(
        packet.header.id == 0
            && !packet.header.query
            && !packet.header.truncated
            && packet.header.response_code == ResponseCode::NoError,
        "DNS failure"
    );
    ensure!(
        packet.questions.len() == 1
            && packet.questions[0]
                .qname
                .to_string()
                .eq_ignore_ascii_case(host)
            && packet.questions[0].qtype == kind,
        "wrong DNS question"
    );
    let mut name = host.to_owned();
    for _ in 0..8 {
        let mut addresses = vec![];
        let mut alias = None;
        for record in &packet.answers {
            if !record.name.to_string().eq_ignore_ascii_case(&name) {
                continue;
            }
            match &record.data {
                RData::A(v) if kind == QueryType::A => addresses.push(IpAddr::V4(v.0)),
                RData::AAAA(v) if kind == QueryType::AAAA => addresses.push(IpAddr::V6(v.0)),
                RData::CNAME(v) => alias = Some(v.0.to_string()),
                _ => {}
            }
        }
        if !addresses.is_empty() {
            return Ok(addresses);
        }
        let Some(next) = alias else { return Ok(vec![]) };
        name = next;
    }
    bail!("too many DNS aliases")
}

#[cfg(all(test, target_arch = "x86_64", any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    #[test]
    fn only_answers_for_the_requested_domain_are_used() {
        let answer=b"\x00\x00\x81\x80\x00\x01\x00\x01\x00\x00\x00\x00\x04demo\x04test\x00\x00\x01\x00\x01\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04\x7f\x00\x00\x01";
        assert_eq!(
            answers(answer, "demo.test", QueryType::A).unwrap(),
            [IpAddr::V4(Ipv4Addr::LOCALHOST)]
        );
        assert!(answers(answer, "other.test", QueryType::A).is_err());
        assert!(answers(answer, "demo.test", QueryType::AAAA).is_err());
        assert!(answers(&answer[..24], "demo.test", QueryType::A).is_err());
    }
}
