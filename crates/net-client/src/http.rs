use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;

use crate::{CookieJar, NetError, ParsedUrl, Result};

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        let target = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&target))
            .map(|(_, v)| v.as_str())
    }
}

pub fn parse_http_date_ms(raw: &str) -> Option<i64> {
    let cleaned = raw.trim().replace('-', " ");
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let offset = if tokens.first().map(|t| t.ends_with(',')).unwrap_or(false) {
        1
    } else {
        0
    };
    if tokens.len() < offset + 4 {
        return None;
    }

    let day: i64 = tokens[offset].parse().ok()?;
    let month: i64 = match tokens[offset + 1].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let mut year: i64 = tokens[offset + 2].parse().ok()?;
    if year < 100 {
        year += if year >= 70 { 1900 } else { 2000 };
    }

    let mut hms = tokens[offset + 3].split(':');
    let hour: i64 = hms.next()?.parse().ok()?;
    let minute: i64 = hms.next()?.parse().ok()?;
    let second: i64 = hms.next()?.parse().ok()?;
    if !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(secs * 1_000)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn split_host_port(raw_url: &str) -> Result<(String, u16, String)> {
    let parsed = ParsedUrl::parse(raw_url)?;
    if parsed.scheme != "http" {
        return Err(NetError::InvalidUrl(format!(
            "transporte atual suporta http:// (recebido: {raw_url})"
        )));
    }

    let rest = raw_url.split_once("://").map(|(_, r)| r).unwrap_or("");
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (
            h.trim().to_ascii_lowercase(),
            p.trim()
                .parse::<u16>()
                .map_err(|_| NetError::InvalidUrl(raw_url.to_string()))?,
        ),
        None => (parsed.host, 80),
    };

    Ok((host, port, path_and_query.to_string()))
}

fn resolve_location(base_url: &str, location: &str) -> Result<String> {
    if location.starts_with("http://") || location.starts_with("https://") {
        return Ok(location.to_string());
    }
    let (scheme, rest) = base_url
        .split_once("://")
        .ok_or_else(|| NetError::InvalidUrl(base_url.to_string()))?;
    let authority = rest.split('/').next().unwrap_or(rest);
    if location.starts_with('/') {
        Ok(format!("{scheme}://{authority}{location}"))
    } else {
        Ok(format!("{scheme}://{authority}/{location}"))
    }
}

pub fn request_with_redirects(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    content_type: Option<&str>,
    max_redirects: usize,
) -> Result<HttpResponse> {
    request_with_redirects_headers(jar, method, url, body, content_type, None, max_redirects)
}

pub fn request_with_redirects_headers(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    content_type: Option<&str>,
    extra_headers: Option<&HashMap<String, String>>,
    max_redirects: usize,
) -> Result<HttpResponse> {
    if current_proxy_url().is_some() { return request_https_with_ca_headers(jar, method, url, body, content_type, extra_headers, None); } let mut current_method = method.to_ascii_uppercase();
    let mut current_url = url.to_string();
    let mut current_body = body.map(str::to_string);

    for _ in 0..=max_redirects {
        let resp = send_once(
            jar,
            &current_method,
            &current_url,
            current_body.as_deref(),
            content_type,
            extra_headers,
        )?;

        let is_redirect = matches!(resp.status, 301 | 302 | 303 | 307 | 308);
        if !is_redirect {
            return Ok(resp);
        }

        let Some(location) = resp.header("location") else {
            return Ok(resp);
        };
        current_url = resolve_location(&current_url, location)?;

        if matches!(resp.status, 301 | 302 | 303) && current_method != "HEAD" {
            current_method = "GET".to_string();
            current_body = None;
        }
    }

    Err(NetError::InvalidUrl(format!(
        "limite de {max_redirects} redirecionamentos excedido"
    )))
}

fn send_once(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    content_type: Option<&str>,
    extra_headers: Option<&HashMap<String, String>>,
) -> Result<HttpResponse> {
    let (host, port, target) = split_host_port(url)?;
    let addr = format!("{host}:{port}");
    let timeout = std::time::Duration::from_secs(current_timeout_secs()); let mut stream = TcpStream::connect(&addr)
        .map_err(|e| NetError::InvalidUrl(format!("falha ao conectar em {addr}: {e}")))?; let _ = stream.set_read_timeout(Some(timeout)); let _ = stream.set_write_timeout(Some(timeout));

    let cookie_header = jar.cookie_header(url, true, false, method == "GET")?;
    let payload = body.unwrap_or("");
    let host_header = if port == 80 {
        host.clone()
    } else {
        format!("{host}:{port}")
    };

    let mut req = format!("{method} {target} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
    if !cookie_header.is_empty() {
        req.push_str(&format!("Cookie: {cookie_header}\r\n"));
    }

    // Headers extras (exceto Content-Type e Content-Length que tratamos abaixo)
    if let Some(headers) = extra_headers {
        for (k, v) in headers {
            let key_lower = k.to_ascii_lowercase();
            if key_lower == "content-type" || key_lower == "content-length" || key_lower == "host" || key_lower == "cookie" {
                continue;
            }
            req.push_str(&format!("{k}: {v}\r\n"));
        }
    }

    if !payload.is_empty() {
        let ctype = content_type.unwrap_or("application/x-www-form-urlencoded");
        req.push_str(&format!("Content-Type: {ctype}\r\n"));
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    req.push_str("\r\n");
    req.push_str(payload);

    stream
        .write_all(req.as_bytes())
        .map_err(|e| NetError::InvalidUrl(format!("falha ao enviar requisição: {e}")))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| NetError::InvalidUrl(format!("falha ao ler status HTTP: {e}")))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| NetError::InvalidUrl(format!("status HTTP inválido: {status_line}")))?;

    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|e| NetError::InvalidUrl(format!("falha ao ler cabeçalho HTTP: {e}")))?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if key.eq_ignore_ascii_case("set-cookie") {
                jar.record_set_cookie(url, &val)?;
            }
            headers.push((key, val));
        }
    }

    let mut body_bytes = Vec::new();
    reader
        .read_to_end(&mut body_bytes)
        .map_err(|e| NetError::InvalidUrl(format!("falha ao ler corpo HTTP: {e}")))?;
    let body = String::from_utf8_lossy(&body_bytes).to_string();

    Ok(HttpResponse {
        url: url.to_string(),
        status,
        headers,
        body,
    })
}

pub fn request_https_with_ca(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    content_type: Option<&str>,
    ca_cert_path: Option<&std::path::Path>,
) -> Result<HttpResponse> {
    request_https_with_ca_headers(jar, method, url, body, content_type, None, ca_cert_path)
}

pub fn request_https_with_ca_headers(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    content_type: Option<&str>,
    extra_headers: Option<&HashMap<String, String>>,
    ca_cert_path: Option<&std::path::Path>,
) -> Result<HttpResponse> {
    let mut cmd = std::process::Command::new("curl.exe");
    let max_time = current_timeout_secs().to_string(); cmd.args(["-sS", "-i", "-L", "--max-redirs", "5", "--max-time", &max_time, "-X", &method.to_ascii_uppercase()]);

    if let Some(proxy) = current_proxy_url() { cmd.arg("--proxy").arg(proxy); } if let Some(ca) = ca_cert_path {
        if !ca.exists() {
            return Err(NetError::InvalidUrl(format!(
                "certificado CA não encontrado: {}",
                ca.display()
            )));
        }
        cmd.arg("--cacert").arg(ca);
    }

    let cookie_header = jar.cookie_header(url, true, false, method.eq_ignore_ascii_case("GET"))?;
    if !cookie_header.is_empty() {
        cmd.arg("-H").arg(format!("Cookie: {cookie_header}"));
    }

    if let Some(headers) = extra_headers {
        for (k, v) in headers {
            let key_lower = k.to_ascii_lowercase();
            if key_lower == "content-type" || key_lower == "cookie" {
                continue;
            }
            cmd.arg("-H").arg(format!("{k}: {v}"));
        }
    }

    if let Some(payload) = body {
        if !payload.is_empty() {
            let ctype = content_type.unwrap_or("application/x-www-form-urlencoded");
            cmd.arg("-H").arg(format!("Content-Type: {ctype}"));
            cmd.arg("--data-raw").arg(payload);
        }
    }

    cmd.arg(url);

    let out = cmd
        .output()
        .map_err(|e| NetError::InvalidUrl(format!("falha ao executar curl.exe: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(NetError::InvalidUrl(format!(
            "falha HTTPS em {url}: {}",
            stderr.trim()
        )));
    }

    let raw = String::from_utf8_lossy(&out.stdout).to_string();
    let mut blocks: Vec<&str> = Vec::new();
    let mut rest = raw.as_str();
    while rest.starts_with("HTTP/") {
        if let Some(pos) = rest.find("\r\n\r\n") {
            blocks.push(&rest[..pos]);
            rest = &rest[pos + 4..];
        } else if let Some(pos) = rest.find("\n\n") {
            blocks.push(&rest[..pos]);
            rest = &rest[pos + 2..];
        } else {
            break;
        }
    }

    let mut status = 0u16;
    let mut headers = Vec::new();
    for block in blocks {
        headers.clear();
        for (idx, line) in block.lines().enumerate() {
            if idx == 0 {
                if let Some(code) = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()) {
                    status = code;
                }
            } else if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_string();
                let val = v.trim().to_string();
                if key.eq_ignore_ascii_case("set-cookie") {
                    jar.record_set_cookie(url, &val)?;
                }
                headers.push((key, val));
            }
        }
    }

    Ok(HttpResponse {
        url: url.to_string(),
        status,
        headers,
        body: rest.to_string(),
    })
}

pub fn identity_headers(jar: &CookieJar) -> std::collections::HashMap<String, String> {
    let mut headers = std::collections::HashMap::new();
    if let Ok(id) = jar.store().ensure_identity() {
        headers.insert("user-agent".to_string(), id.user_agent.clone());
        for (k, v) in id.client_hints() {
            headers.insert(k.to_ascii_lowercase(), v);
        }
    }
    headers
}
pub fn current_timeout_secs() -> u64 {
    std::env::var("VIX_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(15)
}
pub fn current_proxy_url() -> Option<String> {
    std::env::var("VIX_PROXY_URL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}