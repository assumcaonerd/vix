pub mod identity;

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fs2::FileExt;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("erro de I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("erro de SQLite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("erro de JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("perfil já está em uso por outro processo: {0}")]
    Locked(PathBuf),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: Option<i64>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: String,
    #[serde(default)]
    pub partition_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorageEntry {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OriginState {
    pub origin: String,
    pub local_storage: Vec<StorageEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorageState {
    pub cookies: Vec<Cookie>,
    pub origins: Vec<OriginState>,
}

pub struct ProfileStore {
    _lock_file: File,
    conn: Connection,
}

impl ProfileStore {
    pub fn open(dir: impl AsRef<Path>, keep_session_cookies: bool) -> Result<Self> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir)?;

        let lock_path = dir.join("profile.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;

        lock_file
            .try_lock_exclusive()
            .map_err(|_| StoreError::Locked(lock_path))?;

        let conn = Connection::open(dir.join("state.sqlite"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;

        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS profile_meta (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS cookies (
                name          TEXT NOT NULL,
                value         TEXT NOT NULL,
                domain        TEXT NOT NULL,
                path          TEXT NOT NULL,
                expires_at_ms INTEGER,
                http_only     INTEGER NOT NULL,
                secure        INTEGER NOT NULL,
                same_site     TEXT NOT NULL,
                partition_key TEXT NOT NULL DEFAULT '',
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (name, domain, path, partition_key)
            );

            CREATE TABLE IF NOT EXISTS web_storage (
                origin TEXT NOT NULL,
                area   TEXT NOT NULL,
                key    TEXT NOT NULL,
                value  TEXT NOT NULL,
                PRIMARY KEY (origin, area, key)
            );
            ",
        )?;

        if !keep_session_cookies {
            conn.execute("DELETE FROM cookies WHERE expires_at_ms IS NULL", [])?;
        }

        Ok(Self {
            _lock_file: lock_file,
            conn,
        })
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO profile_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM profile_meta WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn upsert_cookie(&self, cookie: &Cookie) -> Result<()> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;

        self.conn.execute(
            "INSERT INTO cookies (
                name, value, domain, path, expires_at_ms,
                http_only, secure, same_site, partition_key, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(name, domain, path, partition_key) DO UPDATE SET
                value = excluded.value,
                expires_at_ms = excluded.expires_at_ms,
                http_only = excluded.http_only,
                secure = excluded.secure,
                same_site = excluded.same_site,
                updated_at_ms = excluded.updated_at_ms",
            params![
                cookie.name,
                cookie.value,
                cookie.domain.to_ascii_lowercase(),
                cookie.path,
                cookie.expires,
                i64::from(cookie.http_only),
                i64::from(cookie.secure),
                cookie.same_site,
                cookie.partition_key,
                now_ms,
            ],
        )?;
        Ok(())
    }

    pub fn set_storage(&self, origin: &str, area: &str, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO web_storage (origin, area, key, value) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(origin, area, key) DO UPDATE SET value = excluded.value",
            params![origin, area, key, value],
        )?;
        Ok(())
    }

    pub fn export_state(&self) -> Result<StorageState> {
        let mut cookie_stmt = self.conn.prepare(
            "SELECT name, value, domain, path, expires_at_ms,
                    http_only, secure, same_site, partition_key
             FROM cookies
             ORDER BY domain, path, name",
        )?;
        let cookies = cookie_stmt
            .query_map([], |row| {
                Ok(Cookie {
                    name: row.get(0)?,
                    value: row.get(1)?,
                    domain: row.get(2)?,
                    path: row.get(3)?,
                    expires: row.get(4)?,
                    http_only: row.get::<_, i64>(5)? != 0,
                    secure: row.get::<_, i64>(6)? != 0,
                    same_site: row.get(7)?,
                    partition_key: row.get(8)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut storage_stmt = self.conn.prepare(
            "SELECT origin, key, value
             FROM web_storage
             WHERE area = 'local'
             ORDER BY origin, key",
        )?;
        let mut by_origin: BTreeMap<String, Vec<StorageEntry>> = BTreeMap::new();
        let rows = storage_stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                StorageEntry {
                    name: row.get(1)?,
                    value: row.get(2)?,
                },
            ))
        })?;
        for item in rows {
            let (origin, entry) = item?;
            by_origin.entry(origin).or_default().push(entry);
        }

        let origins = by_origin
            .into_iter()
            .map(|(origin, local_storage)| OriginState {
                origin,
                local_storage,
            })
            .collect();

        Ok(StorageState { cookies, origins })
    }

    pub fn import_state(&self, state: &StorageState) -> Result<()> {
        for cookie in &state.cookies {
            self.upsert_cookie(cookie)?;
        }
        for origin in &state.origins {
            for entry in &origin.local_storage {
                self.set_storage(&origin.origin, "local", &entry.name, &entry.value)?;
            }
        }
        Ok(())
    }

    pub fn get_storage(&self, origin: &str, area: &str, key: &str) -> Result<Option<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT value FROM web_storage WHERE origin = ?1 AND area = ?2 AND key = ?3",
        )?;
        let mut rows = stmt.query(params![origin, area, key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    pub fn remove_storage(&self, origin: &str, area: &str, key: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM web_storage WHERE origin = ?1 AND area = ?2 AND key = ?3",
            params![origin, area, key],
        )?;
        Ok(())
    }

    pub fn clear_storage(&self, origin: &str, area: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM web_storage WHERE origin = ?1 AND area = ?2",
            params![origin, area],
        )?;
        Ok(())
    }

    pub fn delete_cookie(&self, name: &str, domain: Option<&str>, path: Option<&str>) -> Result<()> {
        match (domain, path) {
            (Some(d), Some(p)) => {
                self.conn.execute(
                    "DELETE FROM cookies WHERE name = ?1 AND domain = ?2 AND path = ?3",
                    params![name, d.trim_start_matches('.').to_ascii_lowercase(), p],
                )?;
            }
            (Some(d), None) => {
                self.conn.execute(
                    "DELETE FROM cookies WHERE name = ?1 AND domain = ?2",
                    params![name, d.trim_start_matches('.').to_ascii_lowercase()],
                )?;
            }
            _ => {
                self.conn.execute("DELETE FROM cookies WHERE name = ?1", params![name])?;
            }
        }
        Ok(())
    }

    pub fn clear_cookies(&self) -> Result<()> {
        self.conn.execute("DELETE FROM cookies", [])?;
        Ok(())
    }
}