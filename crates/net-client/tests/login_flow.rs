use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use net_client::http::{parse_http_date_ms, request_with_redirects};
use net_client::CookieJar;
use profile_store::ProfileStore;

fn temp_profile(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vix-login-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn read_http_request(stream: &mut std::net::TcpStream) -> (String, String, Option<String>, String) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut cookie = None;
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap();
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("cookie") {
                cookie = Some(v.trim().to_string());
            } else if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut buf = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut buf).unwrap();
    }
    (method, path, cookie, String::from_utf8_lossy(&buf).to_string())
}

#[test]
fn parses_rfc7231_expires_and_keeps_login_across_process_restart() {
    assert!(parse_http_date_ms("Wed, 21 Oct 2099 07:28:00 GMT").unwrap() > 4_000_000_000_000);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().unwrap();
            let (method, path, cookie, body) = read_http_request(&mut sock);
            let resp = match (method.as_str(), path.as_str()) {
                ("POST", "/login") if body == "user=dev" => concat!(
                    "HTTP/1.1 302 Found\r\n",
                    "Location: /conta\r\n",
                    "Set-Cookie: session=ok-123; Path=/; Expires=Wed, 21 Oct 2099 07:28:00 GMT; HttpOnly; SameSite=Lax\r\n",
                    "Content-Length: 0\r\n",
                    "Connection: close\r\n\r\n"
                )
                .to_string(),
                ("GET", "/conta") if cookie.as_deref() == Some("session=ok-123") => {
                    let msg = "autenticado:dev";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
                        msg.len()
                    )
                }
                _ => "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string(),
            };
            sock.write_all(resp.as_bytes()).unwrap();
        }
    });

    let dir = temp_profile("http-login");
    let base = format!("http://127.0.0.1:{port}");

    {
        let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
        let resp = request_with_redirects(
            &jar,
            "POST",
            &format!("{base}/login"),
            Some("user=dev"),
            Some("application/x-www-form-urlencoded"),
            5,
        )
        .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, "autenticado:dev");
    }

    let reopened = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    let conta = request_with_redirects(&reopened, "GET", &format!("{base}/conta"), None, None, 5)
        .unwrap();
    assert_eq!(conta.status, 200);
    assert_eq!(conta.body, "autenticado:dev");

    drop(reopened);
    server.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}
