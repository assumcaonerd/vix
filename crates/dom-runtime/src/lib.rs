pub mod dom_tree;
mod v8_engine;

use net_client::{CookieJar, NetError, ParsedUrl};
use profile_store::StoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomError {
    #[error("erro de rede/cookie: {0}")]
    Net(#[from] NetError),
    #[error("erro de armazenamento: {0}")]
    Store(#[from] StoreError),
}

pub type Result<T> = std::result::Result<T, DomError>;

pub struct PageContext {
    url: String,
    origin: String,
    html: String,
    jar: CookieJar,
}

impl PageContext {
    pub fn new(url: impl Into<String>, html: impl Into<String>, jar: CookieJar) -> Result<Self> {
        let url = url.into();
        let origin = extract_origin(&url)?;
        Ok(Self {
            url,
            origin,
            html: html.into(),
            jar,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn jar(&self) -> &CookieJar {
        &self.jar
    }

    pub fn into_jar(self) -> CookieJar {
        self.jar
    }

    /// Equivale à leitura de `document.cookie` (oculta cookies `HttpOnly`).
    pub fn document_cookie(&self) -> Result<String> {
        Ok(self.jar.cookie_header(&self.url, false, false, true)?)
    }

    /// Equivale à escrita em `document.cookie` (ignora tentativa de criar `HttpOnly`).
    pub fn set_document_cookie(&self, assignment: &str) -> Result<bool> {
        let filtered: Vec<&str> = assignment
            .split(';')
            .filter(|part| !part.trim().eq_ignore_ascii_case("httponly"))
            .collect();
        let sanitized = filtered.join(";");
        Ok(self.jar.record_set_cookie(&self.url, &sanitized)?)
    }

    pub fn local_storage_set(&self, key: &str, value: &str) -> Result<()> {
        self.jar.store().set_storage(&self.origin, "local", key, value)?;
        Ok(())
    }

    pub fn local_storage_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.jar.store().get_storage(&self.origin, "local", key)?)
    }

    pub fn local_storage_remove(&self, key: &str) -> Result<()> {
        self.jar.store().remove_storage(&self.origin, "local", key)?;
        Ok(())
    }

    pub fn session_storage_set(&self, key: &str, value: &str) -> Result<()> {
        self.jar
            .store()
            .set_storage(&self.origin, "session", key, value)?;
        Ok(())
    }

    pub fn session_storage_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.jar.store().get_storage(&self.origin, "session", key)?)
    }

    pub fn title(&self) -> Option<String> {
        let lower = self.html.to_ascii_lowercase();
        let start = lower.find("<title")?;
        let gt = lower[start..].find('>')? + start + 1;
        let end = lower[gt..].find("</title>")? + gt;
        let text = self.html[gt..end].trim();
        if text.is_empty() {
            None
        } else {
            Some(text.to_string())
        }
    }

    pub fn inner_text(&self) -> String {
        let mut out = String::new();
        let mut in_tag = false;
        let mut tag_buf = String::new();
        let mut skip_depth = 0usize;

        for ch in self.html.chars() {
            if ch == '<' {
                in_tag = true;
                tag_buf.clear();
                continue;
            }
            if in_tag {
                if ch == '>' {
                    in_tag = false;
                    let tag = tag_buf.trim().to_ascii_lowercase();
                    let name = tag.split_whitespace().next().unwrap_or("");
                    if name == "script" || name == "style" {
                        skip_depth += 1;
                    } else if name == "/script" || name == "/style" {
                        skip_depth = skip_depth.saturating_sub(1);
                    } else if skip_depth == 0 {
                        out.push(' ');
                    }
                } else {
                    tag_buf.push(ch);
                }
                continue;
            }
            if skip_depth == 0 {
                out.push(ch);
            }
        }

        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn extract_origin(raw_url: &str) -> Result<String> {
    let parsed = ParsedUrl::parse(raw_url)?;
    let rest = raw_url.split_once("://").map(|(_, r)| r).unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let port_suffix = match host_port.rsplit_once(':') {
        Some((_, p)) if !p.is_empty() => {
            let default_port = if parsed.scheme == "https" { "443" } else { "80" };
            if p == default_port {
                String::new()
            } else {
                format!(":{p}")
            }
        }
        _ => String::new(),
    };
    Ok(format!("{}://{}{}", parsed.scheme, parsed.host, port_suffix))
}
