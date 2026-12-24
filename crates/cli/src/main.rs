mod video;
mod mcp;

use std::env;
use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process;

use cdp_server::serve_forever;
use mcp::{
    extract_clean_text, extract_links, serve_mcp_http, serve_mcp_stdio, DEFAULT_MAX_CHARS, DEFAULT_MAX_LINKS,
};
use net_client::http::{
    identity_headers, request_https_with_ca_headers, request_with_redirects_headers, HttpResponse,
};
use net_client::CookieJar;
use profile_store::{ProfileStore, StorageState};

struct CliConfig {
    profile: PathBuf,
    keep_session_cookies: bool,
    import_state: Option<PathBuf>,
    export_state: Option<PathBuf>,
    ca_cert: Option<PathBuf>,
    command: Vec<String>,
}

fn print_usage() {
    eprintln!(
        "Uso:\n  \
         vix --profile <pasta> [--keep-session-cookies] [--ca-cert <ca.pem>] [--timeout 15] [--proxy <url>] [--import-state <arq.json>] [--export-state <arq.json>] <comando>\n\n\
         Comandos:\n  \
         get <url>\n  \
         text <url> [--max-chars 8000] [--selector main]\n  \
         links <url> [--max-links 40] [--selector main]\n  \
         post <url> <corpo> [content-type]\n  \
         identity\n  \
         state\n  \
         mcp\n  \
         serve [--port 9222]"
    );
}

fn parse_args() -> Result<CliConfig, String> {
    let mut args = env::args().skip(1);
    let mut profile: Option<PathBuf> = None;
    let mut keep_session_cookies = false;
    let mut import_state: Option<PathBuf> = None;
    let mut export_state: Option<PathBuf> = None;
    let mut ca_cert: Option<PathBuf> = None;
    let mut command = Vec::new();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--profile" => {
                let val = args.next().ok_or("faltou o caminho apos --profile")?;
                profile = Some(PathBuf::from(val));
            }
            "--keep-session-cookies" => keep_session_cookies = true,
            "--timeout" => { let val = args.next().ok_or("faltou o numero apos --timeout")?; let secs: u64 = val.parse().map_err(|_| "timeout invalido")?; if secs == 0 { return Err("timeout deve ser maior que zero".to_string()); } env::set_var("VIX_TIMEOUT_SECS", secs.to_string()); } "--proxy" => { let val = args.next().ok_or("faltou a URL apos --proxy")?; env::set_var("VIX_PROXY_URL", val); } "--ca-cert" => {
                let val = args.next().ok_or("faltou o caminho apos --ca-cert")?;
                ca_cert = Some(PathBuf::from(val));
            }
            "--import-state" => {
                let val = args.next().ok_or("faltou o caminho apos --import-state")?;
                import_state = Some(PathBuf::from(val));
            }
            "--export-state" => {
                let val = args.next().ok_or("faltou o caminho apos --export-state")?;
                export_state = Some(PathBuf::from(val));
            }
            "-h" | "--help" => {
                print_usage();
                process::exit(0);
            }
            _ => {
                command.push(arg);
                command.extend(args);
                break;
            }
        }
    }

    let profile = profile.ok_or("informe --profile <pasta>")?;
    if command.is_empty() {
        return Err(
            "informe um comando: get, text, links, post, identity, state, mcp ou serve".to_string(),
        );
    }

    Ok(CliConfig {
        profile,
        keep_session_cookies,
        import_state,
        export_state,
        ca_cert,
        command,
    })
}

fn send_request(
    jar: &CookieJar,
    method: &str,
    url: &str,
    body: Option<&str>,
    ctype: Option<&str>,
    ca_cert: Option<&std::path::Path>,
) -> Result<HttpResponse, String> {
    if url.to_ascii_lowercase().starts_with("https://") {
        request_https_with_ca_headers(
            jar,
            method,
            url,
            body,
            ctype,
            Some(&identity_headers(jar)),
            ca_cert,
        )
        .map_err(|e| e.to_string())
    } else {
        request_with_redirects_headers(jar, method, url, body, ctype, Some(&identity_headers(jar)), 5)
            .map_err(|e| e.to_string())
    }
}

fn run() -> Result<(), String> {
    let cfg = parse_args()?;
    let store = ProfileStore::open(&cfg.profile, cfg.keep_session_cookies)
        .map_err(|e| e.to_string())?;

    if let Some(path) = &cfg.import_state {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("falha ao ler {}: {e}", path.display()))?;
        let state: StorageState =
            serde_json::from_str(&raw).map_err(|e| format!("JSON de estado invalido: {e}"))?;
        store.import_state(&state).map_err(|e| e.to_string())?;
    }

    if cfg.command[0] == "serve" {
        let port: u16 = match cfg.command.get(1).map(String::as_str) {
            Some("--port") => cfg
                .command
                .get(2)
                .ok_or("faltou o numero apos --port")?
                .parse()
                .map_err(|_| "porta invalida")?,
            None => 9222,
            Some(other) => return Err(format!("opcao invalida em serve: {other}")),
        };

        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("falha ao abrir 127.0.0.1:{port}: {e}"))?;
        println!("Vix CDP ouvindo em ws://127.0.0.1:{port}/devtools/browser");
        serve_forever(&listener, store, port, cfg.ca_cert.clone()).map_err(|e| e.to_string())?;
        return Ok(());
    }

    let jar = CookieJar::new(store);

    if cfg.command[0] == "mcp" {
        let mut use_http = false; let mut port: u16 = 8787; let mut idx = 1usize; while idx < cfg.command.len() { match cfg.command[idx].as_str() { "--http" => { use_http = true; idx += 1; } "--port" => { let v = cfg.command.get(idx + 1).ok_or("faltou a porta apos --port")?; port = v.parse().map_err(|_| "porta invalida")?; idx += 2; } other => return Err(format!("opcao invalida em mcp: {other}")), } } if use_http { return serve_mcp_http(port, jar, cfg.ca_cert.as_deref()); } return serve_mcp_stdio(jar, cfg.ca_cert.as_deref());
    }

    match cfg.command[0].as_str() {
        "get" => {
            let url = cfg.command.get(1).ok_or("uso: get <url>")?;
            let resp = send_request(&jar, "GET", url, None, None, cfg.ca_cert.as_deref())?;
            println!("HTTP {} {}", resp.status, resp.url);
            if !resp.body.is_empty() {
                println!("{}", resp.body);
            }
        }
        "text" => { if let Some(u) = cfg.command.get(1) { if let Some(transcript) = video::fetch_youtube_transcript(u) { let mut limit = DEFAULT_MAX_CHARS; let mut k = 2usize; while k + 1 < cfg.command.len() { if cfg.command[k] == "--max-chars" { if let Ok(n) = cfg.command[k + 1].parse::<usize>() { limit = n; } } k += 1; } let chars: String = transcript.chars().take(limit).collect(); println!("{chars}"); return Ok(()); } }
            let url = cfg
                .command
                .get(1)
                .ok_or("uso: text <url> [--max-chars 8000] [--selector main]")?;
            let mut max_chars = DEFAULT_MAX_CHARS;
            let mut selector: Option<String> = None;
            let mut idx = 2usize;
            while idx < cfg.command.len() {
                match cfg.command[idx].as_str() {
                    "--max-chars" => {
                        let val = cfg
                            .command
                            .get(idx + 1)
                            .ok_or("faltou o numero apos --max-chars")?;
                        max_chars = val.parse::<usize>().map_err(|_| "max-chars invalido")?;
                        idx += 2;
                    }
                    "--selector" => {
                        let val = cfg
                            .command
                            .get(idx + 1)
                            .ok_or("faltou a tag apos --selector")?;
                        selector = Some(val.clone());
                        idx += 2;
                    }
                    other => return Err(format!("opcao invalida em text: {other}")),
                }
            }
            let resp = send_request(&jar, "GET", url, None, None, cfg.ca_cert.as_deref())?;
            let (clean, jar_after) =
                extract_clean_text(&resp.url, &resp.body, jar, max_chars, selector.as_deref());
            println!("HTTP {} {}\n\n{}", resp.status, resp.url, clean);
            if let Some(path) = &cfg.export_state {
                let state = jar_after.store().export_state().map_err(|e| e.to_string())?;
                let json = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
                fs::write(path, json)
                    .map_err(|e| format!("falha ao gravar {}: {e}", path.display()))?;
            }
            return Ok(());
        }
        "links" => {
            let url = cfg
                .command
                .get(1)
                .ok_or("uso: links <url> [--max-links 40] [--selector main]")?;
            let mut max_links = DEFAULT_MAX_LINKS;
            let mut selector: Option<String> = None;
            let mut idx = 2usize;
            while idx < cfg.command.len() {
                match cfg.command[idx].as_str() {
                    "--max-links" => {
                        let val = cfg
                            .command
                            .get(idx + 1)
                            .ok_or("faltou o numero apos --max-links")?;
                        max_links = val.parse::<usize>().map_err(|_| "max-links invalido")?;
                        idx += 2;
                    }
                    "--selector" => {
                        let val = cfg
                            .command
                            .get(idx + 1)
                            .ok_or("faltou a tag apos --selector")?;
                        selector = Some(val.clone());
                        idx += 2;
                    }
                    other => return Err(format!("opcao invalida em links: {other}")),
                }
            }
            let resp = send_request(&jar, "GET", url, None, None, cfg.ca_cert.as_deref())?;
            let list = extract_links(&resp.url, &resp.body, max_links, selector.as_deref());
            println!("HTTP {} {}\n\n{}", resp.status, resp.url, list);
        }
        "post" => {
            let url = cfg
                .command
                .get(1)
                .ok_or("uso: post <url> <corpo> [content-type]")?;
            let body = cfg.command.get(2).map(String::as_str).unwrap_or("");
            let ctype = cfg.command.get(3).map(String::as_str);
            let resp =
                send_request(&jar, "POST", url, Some(body), ctype, cfg.ca_cert.as_deref())?;
            println!("HTTP {} {}", resp.status, resp.url);
            if !resp.body.is_empty() {
                println!("{}", resp.body);
            }
        }
        "identity" => {
            let id = jar.store().ensure_identity().map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::json!({
                    "fingerprintSeed": id.fingerprint_seed,
                    "userAgent": id.user_agent,
                    "platform": id.platform,
                    "timezone": id.timezone,
                    "locale": id.locale,
                    "hardwareConcurrency": id.hardware_concurrency,
                    "deviceMemory": id.device_memory,
                    "screen": format!("{}x{}", id.screen_width, id.screen_height)
                })
            );
        }
        "state" => {
            let state = jar.store().export_state().map_err(|e| e.to_string())?;
            let json = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
            println!("{json}");
        }
        other => return Err(format!("comando desconhecido: {other}")),
    }

    if let Some(path) = &cfg.export_state {
        let state = jar.store().export_state().map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
        fs::write(path, json)
            .map_err(|e| format!("falha ao gravar {}: {e}", path.display()))?;
    }

    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("erro: {err}");
        print_usage();
        process::exit(1);
    }
}
