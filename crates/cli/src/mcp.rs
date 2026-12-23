use std::io::{self, BufRead, Write};
use std::path::Path;

use dom_runtime::PageContext;
use net_client::http::{identity_headers, request_https_with_ca_headers, request_with_redirects_headers, HttpResponse};
use net_client::CookieJar;
use serde_json::{json, Value};

pub const DEFAULT_MAX_CHARS: usize = 8_000;

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}\n...[truncado em {max_chars} caracteres]")
    } else {
        head
    }
}

pub fn extract_clean_text(url: &str, html: &str, jar: CookieJar, max_chars: usize) -> (String, CookieJar) {
    match PageContext::new(url, html, jar) {
        Ok(page) => {
            let title = page.title().unwrap_or_default();
            let body = page.inner_text();
            let combined = if title.is_empty() {
                body
            } else if body.is_empty() {
                title
            } else {
                format!("# {title}\n\n{body}")
            };
            let cleaned = truncate_chars(&combined, max_chars);
            (cleaned, page.into_jar())
        }
        Err(_) => {
            panic!("URL invalida apos resposta HTTP: {url}");
        }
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
                        "serverInfo": { "name": "vix", "version": "0.3.0" }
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
                            "description": "Busca uma URL usando o perfil persistente do Vix e retorna apenas titulo e texto visivel truncado para economizar tokens.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "url": { "type": "string" },
                                    "max_chars": { "type": "integer", "default": DEFAULT_MAX_CHARS }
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
                                    "max_chars": { "type": "integer", "default": DEFAULT_MAX_CHARS }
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
        "vix_fetch_text" => {
            let Some(url) = args.get("url").and_then(Value::as_str) else {
                return (Err("parametro 'url' obrigatorio".to_string()), jar);
            };
            let max_chars = args
                .get("max_chars")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(DEFAULT_MAX_CHARS);

            match send_http(&jar, "GET", url, None, None, ca_cert) {
                Ok(resp) => {
                    let (clean, back_jar) = extract_clean_text(&resp.url, &resp.body, jar, max_chars);
                    (Ok(format!("HTTP {} {}\n\n{}", resp.status, resp.url, clean)), back_jar)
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

            match send_http(&jar, "POST", url, Some(body), ctype, ca_cert) {
                Ok(resp) => {
                    let (clean, back_jar) = extract_clean_text(&resp.url, &resp.body, jar, max_chars);
                    (Ok(format!("HTTP {} {}\n\n{}", resp.status, resp.url, clean)), back_jar)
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
