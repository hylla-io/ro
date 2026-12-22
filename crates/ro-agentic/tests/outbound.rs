//! ro's own model calls follow the person's proxy setting. In a process of
//! its own, since it changes the app-wide setting.
#![cfg(feature = "provider-transport")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ro_agentic::lead::{list_models, LeadSecret, LeadTarget};
use ro_agentic::outbound::Outbound;
use ro_agentic::work_model::WorkModelError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Records the request line of every connection and answers 502.
async fn recording_proxy() -> (Arc<Mutex<Vec<String>>>, std::net::SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let lines = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
                match socket.read(&mut byte).await {
                    Ok(1) => head.push(byte[0]),
                    _ => break,
                }
            }
            let line = String::from_utf8_lossy(&head)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned();
            lines.lock().unwrap().push(line);
            let _ = socket
                .write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .await;
        }
    });
    (seen, address)
}

/// One test, so the cases change the app-wide setting in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_calls_go_to_the_proxy_set_in_ro_or_are_not_sent() {
    let (seen, proxy) = recording_proxy().await;
    let target = LeadTarget::compatible("https://models.ro-test.example/v1").unwrap();
    let secret = LeadSecret::new("test-key".into()).unwrap();

    // An HTTP proxy: the call goes to it, never to the site.
    Outbound::app().set_app_proxy(ro_core::proxy::from_settings("http", &proxy.to_string()));
    let through = tokio::time::timeout(Duration::from_secs(20), list_models(&target, &secret))
        .await
        .unwrap();
    assert!(through.is_err());
    assert_eq!(
        seen.lock().unwrap().clone(),
        ["CONNECT models.ro-test.example:443 HTTP/1.1"]
    );

    // A SOCKS proxy: nothing is sent, and the caller learns why.
    Outbound::app().set_app_proxy(ro_core::proxy::from_settings("socks5", &proxy.to_string()));
    assert_eq!(
        list_models(&target, &secret).await.err(),
        Some(WorkModelError::ProxyPaused)
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(seen.lock().unwrap().len(), 1);

    // A local model never leaves this device, so it is never paused.
    let local = LeadTarget::compatible(&format!("http://127.0.0.1:{}/v1", proxy.port())).unwrap();
    let _ = list_models(&local, &secret).await;
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert_eq!(seen.lock().unwrap()[1], "GET /v1/models HTTP/1.1");

    Outbound::app().set_app_proxy(None);
}
