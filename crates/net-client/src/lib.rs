pub mod http;

use std::time::{SystemTime, UNIX_EPOCH};

use profile_store::{Cookie, ProfileStore, StoreError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("URL inválida: {0}")]
    InvalidUrl(String),
    #[error("cabeçalho Set-Cookie inválido: {0}")]
    InvalidSetCookie(String),
    #[error("erro ao persistir perfil: {0}")]
    Store(#[from] StoreError),
}

pub type Result<T> = std::result::Result<T, NetError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub path: String,
}

impl ParsedUrl {
    pub fn parse(raw: &str) -> Result<Self> {
        let (scheme, rest) = raw
            .split_once("://")
            .ok_or_else(|| NetError::InvalidUrl(raw.to_string()))?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(NetError::InvalidUrl(raw.to_string()));
        }

        let (authority, path_part) = match rest.find(['/', '?', '#']) {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };

        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let host = host_port
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if host.is_empty() {
            return Err(NetError::InvalidUrl(raw.to_string()));
        }

        let path_only = path_part.split(['?', '#']).next().unwrap_or("/");
        let path = if path_only.starts_with('/') {
            path_only.to_string()
        } else {
            "/".to_string()
        };

        Ok(Self { scheme, host, path })
    }

    pub fn is_secure(&self) -> bool {
        self.scheme == "https"
    }
}

pub struct CookieJar {
    store: ProfileStore,
}

impl CookieJar {
    pub fn new(store: ProfileStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &ProfileStore {
        &self.store
    }

    pub fn into_store(self) -> ProfileStore {
        self.store
    }

    pub fn record_set_cookie(&self, request_url: &str, header: &str) -> Result<bool> {
        let now_ms = current_time_ms();
        self.record_set_cookie_at(request_url, header, now_ms)
    }

    pub fn record_set_cookie_at(
        &self,
        request_url: &str,
        header: &str,
        now_ms: i64,
    ) -> Result<bool> {
        let url = ParsedUrl::parse(request_url)?;
        let mut parts = header.split(';');
        let name_value = parts
            .next()
            .map(str::trim)
            .ok_or_else(|| NetError::InvalidSetCookie(header.to_string()))?;

        let (name, value) = name_value
            .split_once('=')
            .ok_or_else(|| NetError::InvalidSetCookie(header.to_string()))?;
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() {
            return Err(NetError::InvalidSetCookie(header.to_string()));
        }

        let mut domain = url.host.clone();
        let mut path = default_cookie_path(&url.path);
        let mut expires: Option<i64> = None;
        let mut max_age: Option<i64> = None;
        let mut http_only = false;
        let mut secure = false;
        let mut same_site = "Lax".to_string();

        for raw_attr in parts {
            let attr = raw_attr.trim();
            if attr.is_empty() {
                continue;
            }
            let (k, v) = match attr.split_once('=') {
                Some((k, v)) => (k.trim().to_ascii_lowercase(), Some(v.trim())),
                None => (attr.to_ascii_lowercase(), None),
            };
            match (k.as_str(), v) {
                ("domain", Some(d)) => {
                    let normalized = d.trim_start_matches('.').to_ascii_lowercase();
                    if !normalized.is_empty() {
                        domain = normalized;
                    }
                }
                ("path", Some(p)) if p.starts_with('/') => {
                    path = p.to_string();
                }
                ("max-age", Some(secs)) => {
                    if let Ok(parsed) = secs.parse::<i64>() {
                        max_age = Some(parsed);
                    }
                }
                ("expires", Some(ts_ms)) => {
                    if let Ok(parsed) = ts_ms.parse::<i64>() { expires = Some(parsed); } else if let Some(parsed) = http::parse_http_date_ms(ts_ms) { expires = Some(parsed); }
                }
                ("httponly", _) => http_only = true,
                ("secure", _) => secure = true,
                ("samesite", Some(s)) => {
                    same_site = match s.to_ascii_lowercase().as_str() {
                        "strict" => "Strict".to_string(),
                        "none" => "None".to_string(),
                        _ => "Lax".to_string(),
                    };
                }
                _ => {}
            }
        }

        if !domain_matches(&url.host, &domain) {
            return Ok(false);
        }

        if same_site == "None" && !secure {
            return Ok(false);
        }

        let resolved_expires = match max_age {
            Some(secs) if secs <= 0 => Some(now_ms - 1),
            Some(secs) => Some(now_ms.saturating_add(secs.saturating_mul(1000))),
            None => expires,
        };

        self.store.upsert_cookie(&Cookie {
            name: name.to_string(),
            value: value.to_string(),
            domain,
            path,
            expires: resolved_expires,
            http_only,
            secure,
            same_site,
            partition_key: String::new(),
        })?;

        Ok(true)
    }

    pub fn cookie_header(
        &self,
        request_url: &str,
        include_http_only: bool,
        is_cross_site: bool,
        is_top_level_get: bool,
    ) -> Result<String> {
        let now_ms = current_time_ms();
        self.cookie_header_at(
            request_url,
            include_http_only,
            is_cross_site,
            is_top_level_get,
            now_ms,
        )
    }

    pub fn cookie_header_at(
        &self,
        request_url: &str,
        include_http_only: bool,
        is_cross_site: bool,
        is_top_level_get: bool,
        now_ms: i64,
    ) -> Result<String> {
        let url = ParsedUrl::parse(request_url)?;
        let state = self.store.export_state()?;

        let mut matched: Vec<&Cookie> = state
            .cookies
            .iter()
            .filter(|c| {
                if let Some(exp) = c.expires {
                    if exp <= now_ms {
                        return false;
                    }
                }
                if c.http_only && !include_http_only {
                    return false;
                }
                if c.secure && !url.is_secure() {
                    return false;
                }
                if !domain_matches(&url.host, &c.domain) {
                    return false;
                }
                if !path_matches(&url.path, &c.path) {
                    return false;
                }
                if is_cross_site {
                    match c.same_site.as_str() {
                        "Strict" => return false,
                        "Lax" if !is_top_level_get => return false,
                        _ => {}
                    }
                }
                true
            })
            .collect();

        matched.sort_by(|a, b| b.path.len().cmp(&a.path.len()).then_with(|| a.name.cmp(&b.name)));

        Ok(matched
            .into_iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; "))
    }
}

fn domain_matches(host: &str, cookie_domain: &str) -> bool {
    if host == cookie_domain {
        return true;
    }
    host.ends_with(cookie_domain)
        && host.as_bytes().get(host.len() - cookie_domain.len() - 1) == Some(&b'.')
}

fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if request_path.starts_with(cookie_path) {
        if cookie_path.ends_with('/') {
            return true;
        }
        return request_path.as_bytes().get(cookie_path.len()) == Some(&b'/');
    }
    false
}

fn default_cookie_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_string();
    }
    match request_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => request_path[..idx].to_string(),
    }
}

fn current_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

