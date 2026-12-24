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
            assert_eq!(send(&endpoints, &prepared(url)).await, Err(ONLY_SLACK), "{url}");
        }
        assert!(Endpoints::workspace("app.slack.com").is_none());
        assert!(Endpoints::workspace("example.com").is_none());
        // A local server is reached by its own address only.
        let local = Endpoints::local("127.0.0.1:9".parse().unwrap()).unwrap();
        assert_eq!(send(&local, &prepared("http://127.0.0.2:9/api/x")).await, Err(ONLY_LOCAL));
    });
}

/// A listener on this machine, its TLS for `host` (speaking `protocol` only) and the certificate.
async fn tls_listener(
    host: &str,
    protocol: &[u8],
) -> (tokio::net::TcpListener, tokio_rustls::TlsAcceptor, rustls::pki_types::CertificateDer<'static>) {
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
    config.alpn_protocols = vec![protocol.to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    (listener, acceptor, cert)
}

/// A TLS server on this machine for `host`, answering one HTTP/1.1 request; its address and
/// the certificate.
async fn tls_server(host: &str) -> (SocketAddr, rustls::pki_types::CertificateDer<'static>) {
    let (listener, acceptor, cert) = tls_listener(host, b"http/1.1").await;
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
        let raw = over_tls(tcp, "example.slack.com", client_config(Some(cert)), "/api/x", (&prepared(""), &|| Ok(())))
            .await
            .unwrap();
        assert_eq!((raw.status, raw.body.as_slice()), (200, br#"{"ok":true}"#.as_slice()));
    });
}

/// Connecting may take long: whether the request may still leave is asked after it, once, and a no
/// is the error as it is.
#[test]
fn a_request_no_longer_ready_once_connected_is_not_written() {
    rt().block_on(async {
        let (addr, cert) = tls_server("example.slack.com").await;
        let tcp = TcpStream::connect(addr).await.unwrap();
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let no = SlackError::Offline { why: "not any more" };
        let ready = || {
            asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(no.clone())
        };
        let prepared = prepared("");
        let sent = over_tls(tcp, "example.slack.com", client_config(Some(cert)), "/api/x", (&prepared, &ready)).await;
        assert_eq!((sent.unwrap_err(), asked.into_inner()), (no.clone(), 1));
        // Over plain HTTP the server sees a connection and not one byte.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let endpoints = Endpoints::local(addr).unwrap();
        let prepared = Prepared::forged(&format!("http://{addr}/api/chat.postMessage"));
        let refuses = || Err(no.clone());
        let seen = async {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            s.read_to_end(&mut got).await.unwrap();
            got
        };
        let (sent, seen) = tokio::join!(send_if(&endpoints, &prepared, &refuses), seen);
        assert_eq!((sent.unwrap_err(), seen), (no.clone(), Vec::new()));
    });
}

/// The same over HTTP/2, which Slack's hosts speak: a no sends no request on the open connection; a
/// yes is asked for before the request leaves, so one whose answer is lost is known to have left.
#[test]
fn a_request_over_http2_is_written_only_after_it_is_asked_for() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    rt().block_on(async {
        for goes in [false, true] {
            let (listener, acceptor, cert) = tls_listener("example.slack.com", b"h2").await;
            let addr = listener.local_addr().unwrap();
            let started = Arc::new(AtomicBool::new(false));
            let asked_first = Arc::clone(&started);
            // Each request that comes is given up unanswered: how many came.
            let server = tokio::spawn(async move {
                let (tcp, _) = listener.accept().await.unwrap();
                // A client that sends nothing may be gone before the connection is set up.
                let Ok(tls) = acceptor.accept(tcp).await else { return 0 };
                let Ok(mut conn) = h2::server::handshake(tls).await else { return 0 };
                let mut came = 0;
                while let Some(Ok((_, mut respond))) = conn.accept().await {
                    assert!(asked_first.load(Ordering::SeqCst), "it left before it was asked for");
                    respond.send_reset(h2::Reason::INTERNAL_ERROR);
                    came += 1;
                }
                came
            });
            let asked = AtomicUsize::new(0);
            let ready = || {
                asked.fetch_add(1, Ordering::SeqCst);
                started.store(goes, Ordering::SeqCst);
                if goes { Ok(()) } else { Err(SlackError::Offline { why: "not any more" }) }
            };
            let tcp = TcpStream::connect(addr).await.unwrap();
            let request = prepared("");
            let config = client_config(Some(cert));
            let sent = over_tls(tcp, "example.slack.com", config, "/api/x", (&request, &ready)).await;
            let lost = if goes { net("no answer") } else { SlackError::Offline { why: "not any more" } };
            assert_eq!((sent.unwrap_err(), asked.into_inner()), (lost, 1));
            let came = tokio::time::timeout(Duration::from_secs(10), server).await.unwrap().unwrap();
            assert_eq!(came, usize::from(goes));
        }
    });
}

#[test]
fn a_server_without_a_trusted_certificate_gets_nothing() {
    rt().block_on(async {
        let (addr, _) = tls_server("example.slack.com").await;
        let tcp = TcpStream::connect(addr).await.unwrap();
        let e = over_tls(tcp, "example.slack.com", client_config(None), "/api/x", (&prepared(""), &|| Ok(())))
            .await
            .unwrap_err();
        assert_eq!(e, net("the secure connection failed"));
        // A certificate for another name is not trusted for this one either.
        let (addr, cert) = tls_server("other.slack.com").await;
        let tcp = TcpStream::connect(addr).await.unwrap();
        let e = over_tls(tcp, "example.slack.com", client_config(Some(cert)), "/api/x", (&prepared(""), &|| Ok(())))
            .await
            .unwrap_err();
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
                send(&local, &prepared(&format!("http://{addr}{path}?_x_num_retries=0"))),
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
        let _ = tokio::time::timeout(Duration::from_secs(2), send(&local, &write)).await;
        let accepted = tokio::time::timeout(Duration::from_secs(2), accept).await;
        assert!(accepted.expect("connected in time").unwrap(), "the allowlist goes through");
    });
}

#[test]
fn a_message_write_is_accepted_only_on_the_api_host_and_never_without_a_team() {
    for name in ["chat.postMessage", "chat.delete"] {
        assert_eq!(allowed(&format!("/api/{name}?_x_id=1"), true, false), Ok(()));
        for (path, api, edge) in [
            (format!("/api/{name}"), false, true),
            (format!("/api/{name}"), false, false),
            (format!("/cache/T1/{name}"), false, true),
            (format!("/cache/T1/{name}"), true, true),
            (format!("/api/{name}/"), true, false),
            (format!("/api/{}", name.replace("chat", "Chat")), true, false),
            (format!("/api/{name}/../reactions.add"), true, false),
        ] {
            assert!(matches!(allowed(&path, api, edge), Err(SlackError::NotAllowed { .. })), "{path} {api} {edge}");
        }
    }
    // Without a team neither is ever built: `request::tests`.
}
