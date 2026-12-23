use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{ProfileStore, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileIdentity {
    pub fingerprint_seed: String,
    pub user_agent: String,
    pub platform: String,
    pub timezone: String,
    pub locale: String,
    pub hardware_concurrency: u32,
    pub device_memory: u32,
    pub screen_width: u32,
    pub screen_height: u32,
}

impl ProfileIdentity {
    /// Gera os headers Client Hints (sec-ch-ua*) coerentes com o User-Agent.
    pub fn client_hints(&self) -> HashMap<String, String> {
        let mut hints = HashMap::new();

        // Extrai a versão major do Chrome do UA
        let major = self
            .user_agent
            .split("Chrome/")
            .nth(1)
            .and_then(|s| s.split('.').next())
            .unwrap_or("131");

        hints.insert(
            "sec-ch-ua".to_string(),
            format!(
                "\"Chromium\";v=\"{major}\", \"Google Chrome\";v=\"{major}\", \"Not_A Brand\";v=\"24\""
            ),
        );
        hints.insert("sec-ch-ua-mobile".to_string(), "?0".to_string());
        hints.insert("sec-ch-ua-platform".to_string(), "\"Windows\"".to_string());

        hints
    }
}

impl ProfileStore {
    /// Carrega a identidade fixa do perfil ou gera e persiste uma única vez na criação.
    pub fn ensure_identity(&self) -> Result<ProfileIdentity> {
        if let Some(seed) = self.get_meta("fingerprint_seed")? {
            return Ok(derive_identity(&seed));
        }

        let seed = generate_seed();
        let identity = derive_identity(&seed);
        self.set_meta("fingerprint_seed", &identity.fingerprint_seed)?;
        self.set_meta("user_agent", &identity.user_agent)?;
        self.set_meta("platform", &identity.platform)?;
        self.set_meta("timezone", &identity.timezone)?;
        self.set_meta("locale", &identity.locale)?;
        self.set_meta(
            "hardware_concurrency",
            &identity.hardware_concurrency.to_string(),
        )?;
        self.set_meta("device_memory", &identity.device_memory.to_string())?;
        self.set_meta(
            "screen",
            &format!("{}x{}", identity.screen_width, identity.screen_height),
        )?;
        Ok(identity)
    }
}

fn generate_seed() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id() as u128;
    format!("{:016x}", splitmix64((nanos as u64) ^ ((pid as u64).rotate_left(17))))
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn derive_identity(seed: &str) -> ProfileIdentity {
    let hash = u64::from_str_radix(seed, 16).unwrap_or_else(|_| {
        seed.bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |acc, b| {
                (acc ^ (b as u64)).wrapping_mul(0x0100_0000_01b3)
            })
    });

    let cores = [4_u32, 8, 12, 16][(hash as usize) % 4];
    let memory = [4_u32, 8, 16][((hash >> 4) as usize) % 3];
    let screens = [(1366_u32, 768_u32), (1440, 900), (1920, 1080), (2560, 1440)];
    let (screen_width, screen_height) = screens[((hash >> 8) as usize) % screens.len()];

    let chrome_versions = ["131.0.6778.85", "130.0.6723.117", "129.0.6668.100", "132.0.6834.83"];
    let chrome_ver = chrome_versions[((hash >> 12) as usize) % chrome_versions.len()];

    let user_agent = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{chrome_ver} Safari/537.36"
    );

    ProfileIdentity {
        fingerprint_seed: seed.to_string(),
        user_agent,
        platform: "Win32".to_string(),
        timezone: "America/Sao_Paulo".to_string(),
        locale: "pt-BR".to_string(),
        hardware_concurrency: cores,
        device_memory: memory,
        screen_width,
        screen_height,
    }
}
