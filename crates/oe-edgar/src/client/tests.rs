use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

fn read_request(stream: &mut TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut input = BufReader::new(stream);
    let mut headers = String::new();
    while input.read_line(&mut headers).unwrap() != 0 && !headers.ends_with("\r\n\r\n") {}
    let mut request = headers.to_ascii_lowercase();
    if let Some(n) = request
        .lines()
        .find_map(|h| h.strip_prefix("content-length: "))
    {
        let mut bytes = vec![0; n.parse().unwrap()];
        input.read_exact(&mut bytes).unwrap();
        request.push_str(std::str::from_utf8(&bytes).unwrap());
    }
    request
}

// One connection per scripted response. Never log request headers.
fn server(replies: Vec<String>) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/start", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let request = read_request(&mut stream);
                stream.write_all(reply.as_bytes()).unwrap();
                request
            })
            .collect()
    });
    (url, handle)
}

fn reply(code: u16, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {code} Test\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn agents_keep_timeouts_direct_connections_and_verified_tls() {
    assert!(matches!(
        EdgarClient::new("Test\n test@example.invalid"),
        Err(EdgarError::UserAgent(_))
    ));
    let sec = EdgarClient::new("Test test@example.invalid").unwrap();
    let other = EdgarClient::other_site(2);
    for (c, seconds) in [(&sec, 30), (&other, 60)] {
        let normal = c.agent.config();
        assert_eq!(normal.timeouts().global, Some(Duration::from_secs(seconds)));
        assert_eq!(normal.timeouts().connect, Some(Duration::from_secs(30)));
        let stream = c.stream_agent.config();
        assert_eq!(stream.timeouts().global, None);
        assert_eq!(stream.timeouts().connect, Some(Duration::from_secs(15)));
        assert_eq!(stream.timeout_per_read(), Some(Duration::from_secs(60)));
        assert_eq!(stream.timeouts().recv_body, None);
        for config in [normal, stream] {
            assert!(config.proxy().is_none());
            let tls = config.tls_config();
            assert!(!tls.disable_verification());
            assert!(matches!(tls.root_certs(), ureq::tls::RootCerts::WebPki));
            assert!(tls.unversioned_rustls_crypto_provider().is_some());
        }
    }
}

#[test]
fn redirects_are_limited_and_never_forward_authorization() {
    let redirect = reply(302, "Location: /next\r\n", "");
    let mut replies = vec![redirect.clone(); 4];
    replies.push(reply(200, "", "ok"));
    replies.extend(vec![redirect; 5]);
    let (url, handle) = server(replies);
    let c = EdgarClient::new("Test test@example.invalid").unwrap();
    let start = Instant::now();
    assert_eq!(c.api_get(&url, Some("fake")).unwrap(), b"ok");
    assert!(start.elapsed() >= Duration::from_millis(480));
    assert!(matches!(
        c.get_bytes(&url),
        Err(EdgarError::Transport { .. })
    ));
    let got = handle.join().unwrap();
    assert!(got[0].contains("authorization: token fake"));
    assert!(got[1].starts_with("get /next "));
    assert!(got[1..].iter().all(|r| !r.contains("authorization:")));
    assert!(got
        .iter()
        .all(|r| r.contains("user-agent: test test@example.invalid\r\n")));
}

#[test]
fn json_post_switches_to_get_on_303_but_is_not_replayed_on_307() {
    let (url, h) = server(vec![
        reply(303, "Location: next\r\n", ""),
        reply(200, "", "ok"),
        reply(307, "Location: /again\r\n", "stop"),
    ]);
    let c = EdgarClient::other_site(100);
    assert_eq!(c.api_post_json(&url, "{}").unwrap(), b"ok");
    assert_eq!(c.api_post_json(&url, "{}").unwrap(), b"stop");
    let requests = h.join().unwrap();
    assert!(requests[0].starts_with("post /start "));
    assert!(requests[0].contains("content-type: application/json"));
    assert!(requests[0].contains("accept: application/json"));
    assert!(requests[0].ends_with("{}"));
    assert!(requests[1].starts_with("get /next "));
}

#[test]
fn api_honors_retry_after_and_server_backoff_but_stops_on_client_errors() {
    let (url, h) = server(vec![
        reply(429, "Retry-After: 1\r\n", ""),
        reply(503, "", ""),
        reply(200, "", "ok"),
        reply(403, "", ""),
        reply(500, "", ""),
    ]);
    let c = EdgarClient::other_site(100);
    let start = Instant::now();
    assert_eq!(c.api_get(&url, None).unwrap(), b"ok");
    assert!(start.elapsed() >= Duration::from_millis(5900));
    assert!(matches!(
        c.api_get(&url, None),
        Err(EdgarError::Status { code: 403, .. })
    ));
    assert!(matches!(
        c.get_bytes(&url),
        Err(EdgarError::Status { code: 500, .. })
    ));
    assert_eq!(h.join().unwrap().len(), 5);
}

#[test]
fn large_bodies_are_not_capped_and_truncated_downloads_are_not_published() {
    let large = "x".repeat(10 * 1024 * 1024 + 1);
    let short = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nabc";
    let (url, h) = server(vec![
        reply(200, "", &large),
        reply(200, "", &large),
        short.into(),
        short.into(),
        reply(200, "", "full"),
    ]);
    let c = EdgarClient::other_site(100);
    assert_eq!(c.get_bytes(&url).unwrap().len(), large.len());
    assert_eq!(c.api_get(&url, None).unwrap().len(), large.len());
    assert!(matches!(c.get_bytes(&url), Err(EdgarError::Body { .. })));
    let dir = std::env::temp_dir().join(format!("oe-download-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("test.zip");
    assert!(matches!(
        c.save_to_file(&url, &path),
        Err(EdgarError::Body { .. })
    ));
    assert!(!path.exists());
    assert_eq!(c.save_to_file(&url, &path).unwrap(), 4);
    assert_eq!(std::fs::read(&path).unwrap(), b"full");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert!(h
        .join()
        .unwrap()
        .iter()
        .all(|r| r.contains("user-agent: ownershipengine/") && !r.contains('@')));
}

#[test]
fn a_deadline_covers_the_body_and_a_fresh_disconnect_is_not_retried() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let h = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        drop(stream);
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n")
            .unwrap();
        thread::sleep(Duration::from_millis(450));
        let _ = stream.write_all(b"late");
    });
    let mut c = EdgarClient::other_site(100);
    c.agent = http::agent("Test", Some(Duration::from_millis(200)));
    assert!(matches!(
        c.get_bytes(&url),
        Err(EdgarError::Transport { .. })
    ));
    assert!(matches!(c.get_bytes(&url), Err(EdgarError::Body { .. })));
    h.join().unwrap();
}

#[test]
fn a_stale_reused_socket_gets_one_fresh_get() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let h = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        assert!(read_request(&mut stream).starts_with("get "));
        drop(stream);
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        stream
            .write_all(reply(200, "", "retried").as_bytes())
            .unwrap();
    });
    let c = EdgarClient::other_site(100);
    assert_eq!(c.get_bytes(&url).unwrap(), b"ok");
    assert_eq!(c.get_bytes(&url).unwrap(), b"retried");
    h.join().unwrap();
}

#[test]
fn retry_after_is_read_and_bounded() {
    assert_eq!(retry_after_seconds(Some("7")), 7);
    assert_eq!(
        retry_after_seconds(Some("Wed, 21 Oct 2026 07:28:00 GMT")),
        60
    );
    assert_eq!(retry_after_seconds(None), 60);
    assert_eq!(retry_after_seconds(Some("999999")), 900);
}
