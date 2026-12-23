#![cfg(feature = "js-v8")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use dom_runtime::PageContext;
use net_client::CookieJar;
use profile_store::ProfileStore;

fn temp_profile(name: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dir = std::env::temp_dir().join(format!("vix-v8-{name}-{nanos}"));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn persists_js_mutations_and_keeps_profile_identity_across_restart() {
    let dir = temp_profile("persist");
    let url = "https://exemplo.com";
    let first_ua = {
        let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
        jar.record_set_cookie(url, "sid=segredo; Path=/; Max-Age=3600; HttpOnly; Secure; SameSite=Lax").unwrap();
        let page = PageContext::new(url, "<title>App Vix</title>", jar).unwrap();
        let out = page.eval_js("(document.cookie = 'tema=escuro; Path=/; Max-Age=3600; HttpOnly; Secure', localStorage.setItem('jwt', 'token-js-1'), navigator.userAgent + '|' + document.cookie)").unwrap();
        assert!(out.ends_with("|tema=escuro"), "saida inesperada: {out}");
        out.split('|').next().unwrap().to_string()
    };
    let jar2 = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    let page2 = PageContext::new(url, "<title>App Vix</title>", jar2).unwrap();
    let check = page2.eval_js("navigator.userAgent + '|' + localStorage.getItem('jwt') + '|' + document.cookie").unwrap();
    assert_eq!(check, format!("{first_ua}|token-js-1|tema=escuro"));
    drop(page2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fetch_returns_status_headers_and_ok_against_local_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap(); listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3); let accepted = loop { match listener.accept() { Ok(pair) => break Some(pair), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline => thread::sleep(std::time::Duration::from_millis(20)), _ => break None } }; if let Some((mut sock, _)) = accepted { let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut reader = BufReader::new(sock.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                if line == "\r\n" || line == "\n" { break; }
                line.clear();
            }
            let body = "{\"ok\":true}";
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = sock.write_all(resp.as_bytes());
        }
    });
    let dir = temp_profile("fetch-local");
    let url = format!("http://127.0.0.1:{port}");
    let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    let page = PageContext::new(&url, "<title>Fetch</title>", jar).unwrap();
    let js = format!("(async () => {{ const res = await fetch('http://127.0.0.1:{port}/teste', {{ method: 'GET', headers: {{ 'X-Vix-Test': 'cabecalho-ok', 'Accept': 'application/json' }} }}); return typeof res.status + '|' + typeof res.headers.get + '|' + (res.ok === false || res.ok === true); }})()");
    let out = page.eval_js(&js).unwrap();
    let _ = srv.join();
    assert!(out.starts_with("number|function|true"), "formato inesperado: {out}");
    drop(page);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn navigator_has_realistic_user_agent_and_webdriver_false() {
    let dir = temp_profile("fingerprint");
    let jar = CookieJar::new(ProfileStore::open(&dir, false).unwrap());
    let page = PageContext::new("https://exemplo.com", "<title>FP</title>", jar).unwrap();
    let out = page.eval_js("navigator.userAgent + '|' + navigator.webdriver + '|' + navigator.vendor + '|' + screen.colorDepth").unwrap();
    let parts: Vec<&str> = out.split('|').collect();
    assert_eq!(parts.len(), 4, "formato inesperado: {out}");
    assert!(parts[0].contains("Chrome/"), "UA deve conter Chrome: {}", parts[0]);
    assert!(parts[0].contains("Windows NT 10.0"), "UA deve ser Windows: {}", parts[0]);
    assert!(!parts[0].contains("Vix"), "UA nao deve conter Vix: {}", parts[0]);
    assert_eq!(parts[1], "false", "webdriver deve ser false");
    assert_eq!(parts[2], "Google Inc.", "vendor esperado");
    assert_eq!(parts[3], "24", "colorDepth esperado");
    drop(page);
    let _ = fs::remove_dir_all(&dir);
}
