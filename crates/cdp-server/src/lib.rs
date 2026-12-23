use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use dom_runtime::PageContext;
use net_client::http::{identity_headers, request_https_with_ca_headers, request_with_redirects_headers};
use net_client::CookieJar;
use profile_store::{Cookie, ProfileStore};
use serde_json::{json, Value};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CdpError {
    #[error("erro de I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("erro no handshake WebSocket: {0}")]
    Handshake(String),
}

pub type Result<T> = std::result::Result<T, CdpError>;

pub struct CdpSession {
    jar: Option<CookieJar>,
    current_url: String,
    current_title: String,
    target_id: String,
    ca_cert: Option<std::path::PathBuf>,
}

impl CdpSession {
    pub fn new(store: ProfileStore) -> Self {
        Self {
            jar: Some(CookieJar::new(store)),
            current_url: "about:blank".to_string(),
            current_title: String::new(),
            target_id: "page-1".to_string(), ca_cert: None,
        }
    }

    pub fn handle_message(&mut self, raw: &str) -> String {
        let req: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(err) => {
                return json!({
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("JSON inválido: {err}") }
                })
                .to_string();
            }
        };

        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        match self.dispatch(method, &params) {
            Ok(result) => json!({ "id": id, "result": result }).to_string(),
            Err((code, message)) => {
                json!({ "id": id, "error": { "code": code, "message": message } }).to_string()
            }
        }
    }

    fn dispatch(
        &mut self,
        method: &str,
        params: &Value,
    ) -> std::result::Result<Value, (i64, String)> {
        match method {
            "Browser.getVersion" => {
                let id = self
                    .jar.as_ref().unwrap().store()
                    .ensure_identity()
                    .map_err(|e| (-32000, e.to_string()))?;
                Ok(json!({
                    "protocolVersion": "1.3",
                    "product": "Vix/0.1.0",
                    "userAgent": id.user_agent,
                    "fingerprintSeed": id.fingerprint_seed,
                    "platform": id.platform,
                    "timezone": id.timezone,
                    "locale": id.locale,
                    "hardwareConcurrency": id.hardware_concurrency,
                    "deviceMemory": id.device_memory,
                    "screen": {
                        "width": id.screen_width,
                        "height": id.screen_height
                    }
                }))
            }
            "Target.getTargets" => Ok(json!({
                "targetInfos": [{
                    "targetId": self.target_id,
                    "type": "page",
                    "title": self.current_title,
                    "url": self.current_url,
                    "attached": true
                }]
            })),
            "Target.createTarget" => {
                if let Some(url) = params.get("url").and_then(Value::as_str) {
                    self.current_url = url.to_string();
                }
                Ok(json!({ "targetId": self.target_id }))
            }
            "Target.attachToTarget" => Ok(json!({ "sessionId": "session-1" })),
            "Target.closeTarget" => {
                self.current_url = "about:blank".to_string();
                self.current_title.clear();
                Ok(json!({ "success": true }))
            }
            "Network.deleteCookies" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or((-32602, "parâmetro 'name' obrigatório".to_string()))?;
                let domain = params.get("domain").and_then(Value::as_str);
                let path = params.get("path").and_then(Value::as_str);
                self.jar.as_ref().unwrap().store()
                    .delete_cookie(name, domain, path)
                    .map_err(|e| (-32000, e.to_string()))?;
                Ok(json!({}))
            }
            "Network.clearBrowserCookies" | "Storage.clearCookies" => {
                self.jar.as_ref().unwrap().store()
                    .clear_cookies()
                    .map_err(|e| (-32000, e.to_string()))?;
                Ok(json!({}))
            }
            "Runtime.evaluate" => {
                #[cfg(feature = "js-v8")]
                {
                    let expr = params
                        .get("expression")
                        .and_then(Value::as_str)
                        .ok_or((-32602, "parâmetro 'expression' obrigatório".to_string()))?;
                    let eval_url = if self.current_url == "about:blank" {
                        "https://example.com"
                    } else {
                        self.current_url.as_str()
                    };
                    let jar = self
                        .jar
                        .take()
                        .ok_or((-32000, "sessão sem CookieJar ativo".to_string()))?;
                    let page = PageContext::new(eval_url, "", jar)
                        .map_err(|e| (-32000, e.to_string()))?;
                    let eval_res = page.eval_js(expr);
                    self.jar = Some(page.into_jar());
                    let val = eval_res.map_err(|e| (-32000, e.to_string()))?;
                    return Ok(json!({
                        "result": {
                            "type": "string",
                            "value": val
                        }
                    }));
                }
                #[cfg(not(feature = "js-v8"))]
                {
                    let _ = params;
                    Err((
                        -32601,
                        "Runtime.evaluate requer build com --features js-v8".to_string(),
                    ))
                }
            }
            "Page.enable" | "Network.enable" => Ok(json!({})),
            "Page.navigate" => {
                let url = params
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or((-32602, "parâmetro 'url' obrigatório".to_string()))?;
                let jar = self
                    .jar
                    .take()
                    .ok_or((-32000, "sessão sem CookieJar ativo".to_string()))?;
                let resp = match if url.to_ascii_lowercase().starts_with("https://") { request_https_with_ca_headers(&jar, "GET", url, None, None, Some(&identity_headers(&jar)), self.ca_cert.as_deref()) } else { request_with_redirects_headers(&jar, "GET", url, None, None, Some(&identity_headers(&jar)), 5) } {
                    Ok(r) => r,
                    Err(e) => {
                        self.jar = Some(jar);
                        return Err((-32000, e.to_string()));
                    }
                };
                self.current_url = resp.url.clone();

                let page = PageContext::new(&resp.url, &resp.body, jar)
                    .map_err(|e| (-32000, e.to_string()))?;
                self.current_title = page.title().unwrap_or_default();
                self.jar = Some(page.into_jar());

                Ok(json!({
                    "frameId": "frame-1",
                    "loaderId": "loader-1",
                    "status": resp.status,
                    "url": resp.url,
                    "title": self.current_title
                }))
            }
            "Network.getCookies" | "Storage.getCookies" => {
                let state = self
                    .jar.as_ref().unwrap().store()
                    .export_state()
                    .map_err(|e| (-32000, e.to_string()))?;
                let cookies: Vec<Value> = state
                    .cookies
                    .into_iter()
                    .map(|c| {
                        json!({
                            "name": c.name,
                            "value": c.value,
                            "domain": c.domain,
                            "path": c.path,
                            "expires": c.expires.map(|ms| (ms as f64) / 1000.0).unwrap_or(-1.0),
                            "httpOnly": c.http_only,
                            "secure": c.secure,
                            "sameSite": c.same_site,
                            "session": c.expires.is_none()
                        })
                    })
                    .collect();
                Ok(json!({ "cookies": cookies }))
            }
            "Network.setCookies" | "Storage.setCookies" => {
                let items = params
                    .get("cookies")
                    .and_then(Value::as_array)
                    .ok_or((-32602, "parâmetro 'cookies' deve ser um array".to_string()))?;
                for item in items {
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or((-32602, "cookie sem 'name'".to_string()))?;
                    let value = item
                        .get("value")
                        .and_then(Value::as_str)
                        .ok_or((-32602, "cookie sem 'value'".to_string()))?;
                    let domain = item
                        .get("domain")
                        .and_then(Value::as_str)
                        .ok_or((-32602, "cookie sem 'domain'".to_string()))?;
                    let path = item.get("path").and_then(Value::as_str).unwrap_or("/");
                    let expires = item.get("expires").and_then(Value::as_f64).and_then(|s| {
                        if s <= 0.0 {
                            None
                        } else {
                            Some((s * 1000.0) as i64)
                        }
                    });
                    let http_only = item.get("httpOnly").and_then(Value::as_bool).unwrap_or(false);
                    let secure = item.get("secure").and_then(Value::as_bool).unwrap_or(false);
                    let same_site = item
                        .get("sameSite")
                        .and_then(Value::as_str)
                        .unwrap_or("Lax");

                    self.jar.as_ref().unwrap()
                        .store()
                        .upsert_cookie(&Cookie {
                            name: name.to_string(),
                            value: value.to_string(),
                            domain: domain.trim_start_matches('.').to_string(),
                            path: path.to_string(),
                            expires,
                            http_only,
                            secure,
                            same_site: same_site.to_string(),
                            partition_key: String::new(),
                        })
                        .map_err(|e| (-32000, e.to_string()))?;
                }
                Ok(json!({}))
            }
            other => Err((
                -32601,
                format!("método CDP ainda não suportado pelo Vix: {other}"),
            )),
        }
    }
}

pub fn serve_single_connection(
    listener: &TcpListener,
    store: ProfileStore,
    port: u16,
) -> Result<SocketAddr> {
    let shared = Arc::new(Mutex::new(CdpSession::new(store)));
    let (stream, addr) = listener.accept()?;
    handle_client(stream, &shared, port)?;
    Ok(addr)
}

/// Atende múltiplas conexões sequenciais (ex.: GET /json/version seguido de WebSocket CDP).
pub fn serve_forever(listener: &TcpListener, store: ProfileStore, port: u16, ca_cert: Option<std::path::PathBuf>) -> Result<()> {
    let mut initial = CdpSession::new(store);
    initial.ca_cert = ca_cert;
    let shared = Arc::new(Mutex::new(initial));
    for incoming in listener.incoming() {
        let stream = incoming?;
        let _ = handle_client(stream, &shared, port);
    }
    Ok(())
}

fn handle_client(
    mut stream: TcpStream,
    session: &Arc<Mutex<CdpSession>>,
    port: u16,
) -> Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let path = request_line.split_whitespace().nth(1).unwrap_or("/");

    let mut ws_key: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("sec-websocket-key") {
                ws_key = Some(v.trim().to_string());
            }
        }
    }

    if ws_key.is_none() && (path == "/json/version" || path == "/json/version/") {
        let body = json!({
            "Browser": "Vix/0.1.0",
            "Protocol-Version": "1.3",
            "User-Agent": session.lock().unwrap_or_else(|e| e.into_inner()).jar.as_ref().unwrap().store().ensure_identity().map(|id| id.user_agent).unwrap_or_else(|_| "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Vix/0.1.0".to_string()),
            "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/browser")
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(resp.as_bytes())?;
        return Ok(());
    }

    let key =
        ws_key.ok_or_else(|| CdpError::Handshake("cabeçalho Sec-WebSocket-Key ausente".into()))?;
    let accept = compute_ws_accept(&key);
    let handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(handshake.as_bytes())?;

    while let Some((opcode, payload)) = read_ws_frame(&mut reader)? {
        match opcode {
            0x1 => {
                let text = String::from_utf8_lossy(&payload);
                let reply = session
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .handle_message(&text);
                write_ws_frame(&mut stream, 0x1, reply.as_bytes())?;
            }
            0x9 => write_ws_frame(&mut stream, 0xA, &payload)?,
            0x8 => {
                let _ = write_ws_frame(&mut stream, 0x8, &[]);
                break;
            }
            _ => {}
        }
    }

    Ok(())
}

fn read_ws_frame(reader: &mut impl Read) -> Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 2];
    if reader.read_exact(&mut head).is_err() {
        return Ok(None);
    }
    let opcode = head[0] & 0x0F;
    let masked = (head[1] & 0x80) != 0;
    let mut len = (head[1] & 0x7F) as u64;

    if len == 126 {
        let mut ext = [0u8; 2];
        reader.read_exact(&mut ext)?;
        len = u16::from_be_bytes(ext) as u64;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        reader.read_exact(&mut ext)?;
        len = u64::from_be_bytes(ext);
    }

    let mut mask = [0u8; 4];
    if masked {
        reader.read_exact(&mut mask)?;
    }

    let mut payload = vec![0u8; len as usize];
    reader.read_exact(&mut payload)?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok(Some((opcode, payload)))
}

fn write_ws_frame(stream: &mut impl Write, opcode: u8, payload: &[u8]) -> Result<()> {
    stream.write_all(&[0x80 | (opcode & 0x0F)])?;
    let len = payload.len();
    if len < 126 {
        stream.write_all(&[len as u8])?;
    } else if len <= u16::MAX as usize {
        stream.write_all(&[126])?;
        stream.write_all(&(len as u16).to_be_bytes())?;
    } else {
        stream.write_all(&[127])?;
        stream.write_all(&(len as u64).to_be_bytes())?;
    }
    stream.write_all(payload)?;
    Ok(())
}

fn compute_ws_accept(client_key: &str) -> String {
    let mut input = client_key.trim().as_bytes().to_vec();
    input.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let digest = sha1(&input);
    base64_encode(&digest)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, val) in [h0, h1, h2, h3, h4].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&val.to_be_bytes());
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

