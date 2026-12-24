use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use std::path::Path;

use dom_runtime::dom_tree::DomTree;
use dom_runtime::PageContext;
use net_client::http::{
    identity_headers, request_https_with_ca_headers, request_with_redirects_headers, HttpResponse,
};
use net_client::CookieJar;
use serde_json::{json, Value};

pub const DEFAULT_MAX_CHARS: usize = 8_000;
pub const DEFAULT_MAX_LINKS: usize = 40;

pub fn decode_html_entities(input: &str) -> String {
    input
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}\n...[truncado em {max_chars} caracteres]")
    } else {
        head
    }
}

pub fn slice_html_by_tag(html: &str, selector: Option<&str>) -> String {
    let Some(raw_tag) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
        return html.to_string();
    };
    let tag = raw_tag
        .trim_start_matches('<')
        .trim_end_matches('>')
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if tag.is_empty() {
        return html.to_string();
    }

    let lower = html.to_ascii_lowercase();
    let open_needle = format!("<{tag}");
    let close_needle = format!("</{tag}>");

    let mut search_from = 0usize;
    while let Some(rel_start) = lower[search_from..].find(&open_needle) {
        let start = search_from + rel_start;
        let after_tag = start + open_needle.len();
        let next_byte = lower.as_bytes().get(after_tag).copied();
        let valid_boundary = matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/'));
        if !valid_boundary {
            search_from = after_tag;
            continue;
        }
        let Some(gt_rel) = lower[after_tag..].find('>') else {
            break;
        };
        let content_start = after_tag + gt_rel + 1;
        if let Some(end_rel) = lower[content_start..].find(&close_needle) {
            return html[content_start..content_start + end_rel].to_string();
        }
        return html[content_start..].to_string();
    }

    html.to_string()
}

fn extract_meta_fallback(html: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let lower = html.to_ascii_lowercase();

    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("<meta") {
        let start = pos + rel;
        let Some(end_rel) = html[start..].find('>') else { break };
        let tag = &html[start..=start + end_rel];
        let tag_l = &lower[start..=start + end_rel];
        pos = start + end_rel + 1;
        if !(tag_l.contains("og:title") || tag_l.contains("og:description")) {
            continue;
        }
        if let Some(c_idx) = tag_l.find("content=") {
            let after = tag[c_idx + 8..].trim_start();
            let q = after.chars().next().unwrap_or('"');
            if q == '"' || q == '\'' {
                if let Some(q_end) = after[1..].find(q) {
                    let val = decode_html_entities(after[1..1 + q_end].trim());
                    if !val.is_empty() {
                        parts.push(val);
                    }
                }
            }
        }
    }

    let mut search = 0usize;
    while let Some(rel) = lower[search..].find("application/ld+json") {
        let start = search + rel;
        if let Some(gt) = html[start..].find('>') {
            let c_start = start + gt + 1;
            if let Some(close) = lower[c_start..].find("</script>") {
                let raw = html[c_start..c_start + close].trim();
                if let Ok(val) = serde_json::from_str::<Value>(raw) {
                    fn walk(v: &Value, out: &mut Vec<String>) {
                        match v {
                            Value::Object(map) => {
                                for k in ["name", "headline", "description", "articleBody", "caption", "text"] {
                                    if let Some(s) = map.get(k).and_then(Value::as_str) {
                                        let t = decode_html_entities(s.trim());
                                        if t.chars().count() > 8 {
                                            out.push(t);
                                        }
                                    }
                                }
                                for next in map.values() {
                                    walk(next, out);
                                }
                            }
                            Value::Array(arr) => {
                                for next in arr {
                                    walk(next, out);
                                }
                            }
                            _ => {}
                        }
                    }
                    walk(&val, &mut parts);
                }
            }
        }
        search = start + 20;
        if search >= html.len() {
            break;
        }
    }

    let mut seen = std::collections::HashSet::new();
    parts.into_iter().filter(|p| seen.insert(p.clone())).collect::<Vec<_>>().join("\n\n")
}
pub fn extract_clean_text(
    url: &str,
    html: &str,
    jar: CookieJar,
    max_chars: usize,
    selector: Option<&str>,
) -> (String, CookieJar) {
    let full_title = PageContext::new(url, html, jar)
        .map(|p| {
            let t = p.title().unwrap_or_default();
            (t, p.into_jar())
        })
        .expect("URL invalida apos resposta HTTP");

    let (title, jar_after_title) = full_title;
    let scoped_html = slice_html_by_tag(html, selector);

    match PageContext::new(url, &scoped_html, jar_after_title) {
        Ok(page) => {
            let mut body = if let Some(sel) = selector.map(str::trim).filter(|s| !s.is_empty()) { let tree = DomTree::from_html(html); if let Some(target) = tree.query_selector(sel) { tree.extract_visible_text(target) } else { page.inner_text() } } else { page.inner_text() }; if body.trim().chars().count() < 120 { let title_l = title.to_ascii_lowercase(); let body_l = body.to_ascii_lowercase(); let meta = extract_meta_fallback(html).split("\n\n").filter(|p| { let pl = p.trim().to_ascii_lowercase(); !pl.is_empty() && !title_l.contains(&pl) && !body_l.contains(&pl) }).collect::<Vec<_>>().join("\n\n"); if !meta.is_empty() { body = if body.trim().is_empty() { meta } else { format!("{body}\n\n{meta}") }; } }
            let combined = if title.is_empty() {
                body
            } else if body.is_empty() {
                title
            } else {
                format!("# {title}\n\n{body}")
            };
            let cleaned = truncate_chars(&decode_html_entities(&combined), max_chars);
            (cleaned, page.into_jar())
        }
        Err(_) => panic!("URL invalida apos resposta HTTP: {url}"),
    }
}

fn resolve_link_url(base_url: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.to_ascii_lowercase().starts_with("javascript:")
        || href.to_ascii_lowercase().starts_with("mailto:")
    {
        return None;
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    let (scheme, rest) = base_url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if href.starts_with("//") {
        return Some(format!("{scheme}:{href}"));
    }
    if href.starts_with('/') {
        return Some(format!("{scheme}://{authority}{href}"));
    }
    Some(format!("{scheme}://{authority}/{href}"))
}

fn extract_href_attr(attrs: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let idx = lower.find("href")?;
    let after = attrs[idx + 4..].trim_start();
    let after_eq = after.strip_prefix('=')?.trim_start();
    if let Some(rest) = after_eq.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some(rest[..end].to_string());
    }
    if let Some(rest) = after_eq.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some(rest[..end].to_string());
    }
    let end = after_eq
        .find(|c: char| c.is_whitespace() || c == '>')
        .unwrap_or(after_eq.len());
    Some(after_eq[..end].to_string())
}

fn strip_inline_tags(fragment: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in fragment.chars() {
        if ch == '<' {
            in_tag = true;
            out.push(' ');
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn extract_links(
    base_url: &str,
    html: &str,
    max_links: usize,
    selector: Option<&str>,
) -> String {
    let scoped = slice_html_by_tag(html, selector);
    let lower = scoped.to_ascii_lowercase();
    let mut seen = HashSet::new();
    let mut lines = Vec::new();
    let mut pos = 0usize;

    while let Some(rel) = lower[pos..].find("<a") {
        let start = pos + rel;
        let next = lower.as_bytes().get(start + 2).copied();
        if !matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>')) {
            pos = start + 2;
            continue;
        }
        let Some(gt_rel) = lower[start + 2..].find('>') else {
            break;
        };
        let attrs = &scoped[start + 2..start + 2 + gt_rel];
        let inner_start = start + 2 + gt_rel + 1;
        let Some(close_rel) = lower[inner_start..].find("</a>") else {
            break;
        };
        let inner = &scoped[inner_start..inner_start + close_rel];
        pos = inner_start + close_rel + 4;

        let Some(raw_href) = extract_href_attr(attrs).map(|h| decode_html_entities(&h)) else {
            continue;
        };
        let Some(resolved) = resolve_link_url(base_url, &raw_href) else {
            continue;
        };
        if !seen.insert(resolved.clone()) {
            continue;
        }
        let label = decode_html_entities(&strip_inline_tags(inner));
        let entry = if label.is_empty() {
            format!("- {resolved}")
        } else {
            format!("- [{label}]({resolved})")
        };
        lines.push(entry);
        if lines.len() >= max_links {
            break;
        }
    }

    if lines.is_empty() {
        "(nenhum link encontrado)".to_string()
    } else {
        lines.join("\n")
    }
}

fn send_http(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    ctype: Option<&str>,
    ca_cert: Option<&Path>,
) -> Result<HttpResponse, String> {
    let headers = identity_headers(jar);
    if url.to_ascii_lowercase().starts_with("https://") {
        request_https_with_ca_headers(jar, method, url, body, ctype, Some(&headers), ca_cert)
            .map_err(|e| e.to_string())
    } else {
        request_with_redirects_headers(jar, method, url, body, ctype, Some(&headers), 5)
            .map_err(|e| e.to_string())
    }
}

pub fn serve_mcp_stdio(jar: CookieJar, ca_cert: Option<&Path>) -> Result<(), String> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut jar_opt = Some(jar);

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("falha ao ler stdin: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let err_msg = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("JSON invalido: {err}") }
                });
                writeln!(stdout, "{err_msg}").map_err(|e| e.to_string())?;
                stdout.flush().map_err(|e| e.to_string())?;
                continue;
            }
        };

        let id = match req.get("id") {
            Some(v) if !v.is_null() => v.clone(),
            _ => continue,
        };

        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let reply = match method {
            "initialize" => {
                let proto = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("2024-11-05");
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": proto,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "vix", "version": "0.8.5" }, "instructions": "Para economizar tokens em toda navegacao web, prefira as ferramentas do Vix: use vix_links antes de abrir paginas desconhecidas, depois vix_fetch_text passando selector (ex.: main ou article) e max_chars enxuto, e vix_post para manter sessoes autenticadas no perfil persistente."
                    }
                })
            }
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        {
                            "name": "vix_fetch_text",
                            "description": "Busca uma URL usando o perfil persistente do Vix e retorna apenas titulo e texto visivel truncado para economizar tokens. Aceita selector opcional por tag (ex.: main ou article).",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "url": { "type": "string" },
                                    "max_chars": { "type": "integer", "default": DEFAULT_MAX_CHARS },
                                    "selector": { "type": "string", "description": "Tag HTML para recortar antes da extracao (ex.: main, article)" }
                                },
                                "required": ["url"]
                            }
                        },
                        {
                            "name": "vix_links",
                            "description": "Lista apenas texto ancora e URL absoluta dos links de uma pagina para navegar sem gastar tokens com o texto completo.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "url": { "type": "string" },
                                    "max_links": { "type": "integer", "default": DEFAULT_MAX_LINKS },
                                    "selector": { "type": "string", "description": "Tag HTML para limitar a busca de links (ex.: main, nav)" }
                                },
                                "required": ["url"]
                            }
                        },
                        {
                            "name": "vix_post",
                            "description": "Envia POST usando o perfil persistente do Vix (salvando cookies de login) e retorna status + texto limpo truncado.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "url": { "type": "string" },
                                    "body": { "type": "string", "default": "" },
                                    "content_type": { "type": "string", "default": "application/x-www-form-urlencoded" },
                                    "max_chars": { "type": "integer", "default": DEFAULT_MAX_CHARS },
                                    "selector": { "type": "string" }
                                },
                                "required": ["url"]
                            }
                        },
                        {
                            "name": "vix_state",
                            "description": "Lista cookies e origens de localStorage salvos no perfil atual do Vix.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {}
                            }
                        }
                    ]
                }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let current_jar = jar_opt.take().ok_or("CookieJar indisponivel")?;

                let (tool_res, next_jar) = call_tool(name, &args, current_jar, ca_cert);
                jar_opt = Some(next_jar);

                match tool_res {
                    Ok(text) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": msg }],
                            "isError": true
                        }
                    }),
                }
            }
            other => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("metodo MCP nao suportado: {other}") }
            }),
        };

        writeln!(stdout, "{reply}").map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn call_tool(
    name: &str,
    args: &Value,
    jar: CookieJar,
    ca_cert: Option<&Path>,
) -> (Result<String, String>, CookieJar) {
    match name {
        "vix_fetch_text" => { if let Some(u) = args.get("url").and_then(Value::as_str) { if let Some(transcript) = crate::video::fetch_youtube_transcript(u) { let limit = args.get("max_chars").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(DEFAULT_MAX_CHARS); return (Ok(truncate_chars(&transcript, limit)), jar); } }
            let Some(url) = args.get("url").and_then(Value::as_str) else {
                return (Err("parametro 'url' obrigatorio".to_string()), jar);
            };
            let max_chars = args
                .get("max_chars")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(DEFAULT_MAX_CHARS);
            let selector = args.get("selector").and_then(Value::as_str);

            match send_http(&jar, "GET", url, None, None, ca_cert) {
                Ok(resp) => {
                    let (clean, back_jar) =
                        extract_clean_text(&resp.url, &resp.body, jar, max_chars, selector);
                    (
                        Ok(format!("HTTP {} {}\n\n{}", resp.status, resp.url, clean)),
                        back_jar,
                    )
                }
                Err(err) => (Err(err), jar),
            }
        }
        "vix_links" => {
            let Some(url) = args.get("url").and_then(Value::as_str) else {
                return (Err("parametro 'url' obrigatorio".to_string()), jar);
            };
            let max_links = args
                .get("max_links")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(DEFAULT_MAX_LINKS);
            let selector = args.get("selector").and_then(Value::as_str);

            match send_http(&jar, "GET", url, None, None, ca_cert) {
                Ok(resp) => {
                    let list = extract_links(&resp.url, &resp.body, max_links, selector);
                    (
                        Ok(format!("HTTP {} {}\n\n{}", resp.status, resp.url, list)),
                        jar,
                    )
                }
                Err(err) => (Err(err), jar),
            }
        }
        "vix_post" => {
            let Some(url) = args.get("url").and_then(Value::as_str) else {
                return (Err("parametro 'url' obrigatorio".to_string()), jar);
            };
            let body = args.get("body").and_then(Value::as_str).unwrap_or("");
            let ctype = args.get("content_type").and_then(Value::as_str);
            let max_chars = args
                .get("max_chars")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(DEFAULT_MAX_CHARS);
            let selector = args.get("selector").and_then(Value::as_str);

            match send_http(&jar, "POST", url, Some(body), ctype, ca_cert) {
                Ok(resp) => {
                    let (clean, back_jar) =
                        extract_clean_text(&resp.url, &resp.body, jar, max_chars, selector);
                    (
                        Ok(format!("HTTP {} {}\n\n{}", resp.status, resp.url, clean)),
                        back_jar,
                    )
                }
                Err(err) => (Err(err), jar),
            }
        }
        "vix_state" => match jar.store().export_state() {
            Ok(state) => match serde_json::to_string_pretty(&state) {
                Ok(json_text) => (Ok(json_text), jar),
                Err(err) => (Err(err.to_string()), jar),
            },
            Err(err) => (Err(err.to_string()), jar),
        },
        other => (Err(format!("ferramenta MCP desconhecida: {other}")), jar),
    }
}

fn is_mcp_authorized(headers_raw: &str, path: &str) -> bool {
    let expected = match std::env::var("VIX_MCP_TOKEN") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => return true,
    };
    let bearer = format!("bearer {}", expected.to_ascii_lowercase());
    for line in headers_raw.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("authorization")
                && v.trim().to_ascii_lowercase() == bearer
            {
                return true;
            }
        }
    }
    if let Some((_, query)) = path.split_once('?') {
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "token" && v == expected {
                    return true;
                }
            }
        }
    }
    false
}

pub fn serve_mcp_http(port: u16, jar: CookieJar, ca_cert: Option<&Path>) -> Result<(), String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("falha ao abrir 127.0.0.1:{port}: {e}"))?;
    println!("Vix MCP HTTP ouvindo em http://127.0.0.1:{port}/mcp");
    let mut jar_opt = Some(jar);

    for stream_res in listener.incoming() {
        let mut stream = match stream_res {
            Ok(s) => s,
            Err(_) => continue,
        };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            match std::io::Read::read(&mut stream, &mut chunk) {
                Ok(0) => break None,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(pos + 4);
                    }
                    if buf.len() > 65_536 {
                        break None;
                    }
                }
                Err(_) => break None,
            }
        };
        let Some(h_end) = header_end else { continue };
        let headers_raw = String::from_utf8_lossy(&buf[..h_end]).to_string();
        let first_line = headers_raw.lines().next().unwrap_or("");
        let mut parts = first_line.split_whitespace();
        let http_method = parts.next().unwrap_or("");
        let full_path = parts.next().unwrap_or("/");
        let route = full_path.split('?').next().unwrap_or("/");

        if http_method.eq_ignore_ascii_case("OPTIONS") {
            let cors = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(cors.as_bytes());
            continue;
        }
        if !is_mcp_authorized(&headers_raw, full_path) {
            let body = r#"{"error":"unauthorized"}"#;
            let resp = format!("HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(resp.as_bytes());
            continue;
        }
        if !http_method.eq_ignore_ascii_case("POST") || (route != "/mcp" && route != "/") {
            let body = r#"{"error":"not found"}"#;
            let resp = format!("HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(resp.as_bytes());
            continue;
        }

        let mut content_len: usize = 0;
        for line in headers_raw.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        while buf.len() - h_end < content_len {
            match std::io::Read::read(&mut stream, &mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let body_end = (h_end + content_len).min(buf.len());
        let body_str = String::from_utf8_lossy(&buf[h_end..body_end]).to_string();
        let req: Value = match serde_json::from_str(body_str.trim()) {
            Ok(v) => v,
            Err(err) => {
                let err_body = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("JSON invalido: {err}") }
                }).to_string();
                let resp = format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err_body}", err_body.len());
                let _ = stream.write_all(resp.as_bytes());
                continue;
            }
        };
        let Some(id) = req.get("id").filter(|v| !v.is_null()).cloned() else {
            let resp = "HTTP/1.1 202 Accepted\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            continue;
        };

        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let reply = match method {
            "initialize" => {
                let proto = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2024-11-05");
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": proto,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "vix", "version": "0.8.5" },
                        "instructions": "Para economizar tokens em toda navegacao web, prefira as ferramentas do Vix: use vix_links antes de abrir paginas desconhecidas, depois vix_fetch_text passando selector (ex.: main ou article) e max_chars enxuto, e vix_post para manter sessoes autenticadas no perfil persistente."
                    }
                })
            }
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        { "name": "vix_fetch_text", "description": "Busca uma URL e retorna titulo e texto limpo truncado.", "inputSchema": { "type": "object", "properties": { "url": { "type": "string" }, "max_chars": { "type": "integer", "default": DEFAULT_MAX_CHARS }, "selector": { "type": "string" } }, "required": ["url"] } },
                        { "name": "vix_links", "description": "Lista texto ancora e URL absoluta dos links.", "inputSchema": { "type": "object", "properties": { "url": { "type": "string" }, "max_links": { "type": "integer", "default": DEFAULT_MAX_LINKS }, "selector": { "type": "string" } }, "required": ["url"] } },
                        { "name": "vix_post", "description": "Envia POST mantendo cookies no perfil.", "inputSchema": { "type": "object", "properties": { "url": { "type": "string" }, "body": { "type": "string", "default": "" }, "content_type": { "type": "string", "default": "application/x-www-form-urlencoded" }, "max_chars": { "type": "integer", "default": DEFAULT_MAX_CHARS }, "selector": { "type": "string" } }, "required": ["url"] } },
                        { "name": "vix_state", "description": "Lista cookies e origens de localStorage salvos no perfil.", "inputSchema": { "type": "object", "properties": {} } }
                    ]
                }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let current_jar = jar_opt.take().ok_or("CookieJar indisponivel")?;
                let (tool_res, next_jar) = call_tool(name, &args, current_jar, ca_cert);
                jar_opt = Some(next_jar);
                match tool_res {
                    Ok(text) => json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }], "isError": false } }),
                    Err(msg) => json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": msg }], "isError": true } }),
                }
            }
            other => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("metodo MCP nao suportado: {other}") } }),
        };
        let out = reply.to_string();
        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        let _ = stream.write_all(resp.as_bytes());
    }
    Ok(())
}