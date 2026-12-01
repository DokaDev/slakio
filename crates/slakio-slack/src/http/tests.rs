//! The wire's rails: only the workspace's hosts, and TLS that trusts only a valid certificate
//! (against a TLS server on this machine with a certificate made for the test).

use super::*;
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn prepared(url: &str) -> Prepared {
    Prepared::forged(url)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

#[test]
fn a_workspace_reaches_its_own_host_and_the_edge_cache_only() {
    rt().block_on(async {
        let endpoints = Endpoints::workspace("example.slack.com").unwrap();
        for url in [
            "https://other.slack.com/api/client.counts",
            "https://status.slack.com/x",
            "https://example.com/api/client.counts",
            "http://example.slack.com/api/client.counts",
            "https://example.slack.com.evil.test/api/x",
        ] {
            assert_eq!(exchange(&endpoints, &prepared(url)).await, Err(ONLY_SLACK), "{url}");
        }
        assert!(Endpoints::workspace("app.slack.com").is_none());
        assert!(Endpoints::workspace("example.com").is_none());
        // A local server is reached by its own address only.
        let local = Endpoints::local("127.0.0.1:9".parse().unwrap()).unwrap();
        assert_eq!(exchange(&local, &prepared("http://127.0.0.2:9/api/x")).await, Err(ONLY_LOCAL));
    });
}

/// A TLS server on this machine for `host`, answering one HTTP/1.1 request; its address and
/// the certificate.
async fn tls_server(host: &str) -> (SocketAddr, rustls::pki_types::CertificateDer<'static>) {
    let key = rcgen::generate_simple_self_signed(vec![host.to_string()]).unwrap();
    let cert = key.cert.der().clone();
    let private = rustls::pki_types::PrivateKeyDer::try_from(key.signing_key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], private)
        .unwrap();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let Ok((tcp, _)) = listener.accept().await else { return };
        let Ok(mut tls) = acceptor.accept(tcp).await else { return };
        let mut buf = vec![0u8; 4096];
        let mut got = Vec::new();
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let Ok(n) = tls.read(&mut buf).await else { return };
            if n == 0 {
                return;
            }
            got.extend_from_slice(&buf[..n]);
        }
        let body = br#"{"ok":true}"#;
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        let _ = tls.write_all(head.as_bytes()).await;
        let _ = tls.write_all(body).await;
        let _ = tls.shutdown().await;
    });
    (addr, cert)
}

fn client_config(trusted: Option<rustls::pki_types::CertificateDer<'static>>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(c) = trusted {
        roots.add(c).unwrap();
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Arc::new(config)
}

#[test]
fn a_request_goes_over_tls_to_a_trusted_server() {
    rt().block_on(async {
        let (addr, cert) = tls_server("example.slack.com").await;
        let tcp = TcpStream::connect(addr).await.unwrap();
        let raw = over_tls(tcp, "example.slack.com", client_config(Some(cert)), "/api/x", &prepared("")).await.unwrap();
        assert_eq!((raw.status, raw.body.as_slice()), (200, br#"{"ok":true}"#.as_slice()));
    });
}

#[test]
fn a_server_without_a_trusted_certificate_gets_nothing() {
    rt().block_on(async {
        let (addr, _) = tls_server("example.slack.com").await;
        let tcp = TcpStream::connect(addr).await.unwrap();
        let e = over_tls(tcp, "example.slack.com", client_config(None), "/api/x", &prepared("")).await.unwrap_err();
        assert_eq!(e, net("the secure connection failed"));
        // A certificate for another name is not trusted for this one either.
        let (addr, cert) = tls_server("other.slack.com").await;
        let tcp = TcpStream::connect(addr).await.unwrap();
        let e =
            over_tls(tcp, "example.slack.com", client_config(Some(cert)), "/api/x", &prepared("")).await.unwrap_err();
        assert_eq!(e, net("the secure connection failed"));
    });
}

#[test]
fn the_live_updates_reach_the_realtime_host_only() {
    rt().block_on(async {
        let endpoints = Endpoints::workspace("example.slack.com").unwrap();
        let opening = |url: &str| Opening { url: url.to_string(), headers: Vec::new(), key: "k".to_string() };
        for url in [
            "wss://example.slack.com/?token=x",
            "wss://wss-backup.slack.com/?token=x",
            "wss://wss-primary.slack.com.evil.test/?token=x",
            "ws://wss-primary.slack.com/?token=x",
            "https://wss-primary.slack.com/?token=x",
            "wss://edgeapi.slack.com/",
        ] {
            assert!(matches!(socket(&endpoints, &opening(url)).await, Err(e) if e == ONLY_SLACK), "{url}");
        }
        let local = Endpoints::local("127.0.0.1:9".parse().unwrap()).unwrap();
        let other = socket(&local, &opening("ws://127.0.0.2:9/?token=x")).await;
        assert!(matches!(other, Err(e) if e == ONLY_LOCAL));
    });
}

#[test]
fn a_forged_prepared_with_a_path_off_the_allowlist_is_refused_before_connecting() {
    rt().block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let local = Endpoints::local(addr).unwrap();
        for path in [
            "/api/chat.update",
            "/api/reactions.add/../x",
            "/api/reactions%2Eadd",
            "/api/Reactions.add",
            "/api//reactions.add",
            "/api/reactions.add/",
            "/api/reactions.add#x",
            "/api/channels/info",
            "/api/",
            "/cache/T1/reactions.add",
            "/cache/T1/../channels/info",
            "/cache//channels/info",
            "/x/api/client.counts",
        ] {
            // Bounded: a path let through would connect and wait for an answer that never comes.
            let e = tokio::time::timeout(
                Duration::from_secs(2),
                exchange(&local, &prepared(&format!("http://{addr}{path}?_x_num_retries=0"))),
            )
            .await
            .unwrap_or_else(|_| panic!("{path}: let through, it connected"));
            assert!(matches!(e, Err(SlackError::NotAllowed { .. })), "{path}: {e:?}");
        }
        // Nothing was connected.
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(accepted.is_err(), "no connection was opened");
        // On Slack's hosts, by the same check (no test ever opens a socket to one): a write on
        // the edge cache's host, or anything there but an edge read, is refused.
        for (path, api, edge) in [
            ("/api/chat.update?a=b", true, false),
            ("/api/reactions.add", false, true),
            ("/cache/T1/reactions.remove", false, true),
            ("/cache/T1/channels/info", true, false),
            (concat!("/api/", "users", "/info"), true, false),
            ("/api/reactions.add/../x", true, false),
        ] {
            assert!(matches!(allowed(path, api, edge), Err(SlackError::NotAllowed { .. })), "{path}");
        }
        for (path, api, edge) in [
            ("/api/reactions.add?_x_id=1", true, false),
            ("/api/reactions.remove", true, false),
            ("/api/client.counts", true, false),
            (concat!("/cache/T1/", "users", "/info?fp=6e"), false, true),
        ] {
            assert_eq!(allowed(path, api, edge), Ok(()), "{path}");
        }
        // An allowed path does connect.
        let accept = tokio::spawn(async move { listener.accept().await.is_ok() });
        let write = prepared(&format!("http://{addr}/api/reactions.add?_x_num_retries=0"));
        let _ = tokio::time::timeout(Duration::from_secs(2), exchange(&local, &write)).await;
        let accepted = tokio::time::timeout(Duration::from_secs(2), accept).await;
        assert!(accepted.expect("connected in time").unwrap(), "the allowlist goes through");
    });
}

#[test]
fn chat_post_message_is_accepted_only_on_the_api_host_and_never_without_a_team() {
    assert_eq!(allowed("/api/chat.postMessage?_x_id=1", true, false), Ok(()));
    for (path, api, edge) in [
        ("/api/chat.postMessage", false, true),
        ("/api/chat.postMessage", false, false),
        ("/cache/T1/chat.postMessage", false, true),
        ("/cache/T1/chat.postMessage", true, true),
        ("/api/chat.postMessage/", true, false),
        ("/api/chat.PostMessage", true, false),
        ("/api/chat.postMessage/../reactions.add", true, false),
    ] {
        assert!(matches!(allowed(path, api, edge), Err(SlackError::NotAllowed { .. })), "{path} {api} {edge}");
    }
    // Without a team a post is never built: `request::post::tests`.
}
