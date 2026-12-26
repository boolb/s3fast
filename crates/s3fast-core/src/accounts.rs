use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Result, S3FastError};
use crate::secrets;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderPreset {
    #[default]
    Aws,
    CloudflareR2,
    MinIo,
    Wasabi,
    BackblazeB2,
    DigitalOcean,
    Custom,
}

impl ProviderPreset {
    pub const ALL: [Self; 7] = [
        Self::Aws,
        Self::CloudflareR2,
        Self::MinIo,
        Self::Wasabi,
        Self::BackblazeB2,
        Self::DigitalOcean,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Aws => "AWS S3",
            Self::CloudflareR2 => "Cloudflare R2",
            Self::MinIo => "MinIO",
            Self::Wasabi => "Wasabi",
            Self::BackblazeB2 => "Backblaze B2",
            Self::DigitalOcean => "DO Spaces",
            Self::Custom => "Custom S3",
        }
    }

    pub fn default_region(self) -> &'static str {
        match self {
            Self::Aws => "us-east-1",
            Self::CloudflareR2 => "auto",
            Self::MinIo => "us-east-1",
            Self::Wasabi => "us-east-1",
            Self::BackblazeB2 => "us-west-004",
            Self::DigitalOcean => "nyc3",
            Self::Custom => "us-east-1",
        }
    }

    pub fn endpoint_hint(self) -> &'static str {
        match self {
            Self::Aws => "",
            Self::CloudflareR2 => "https://<account-id>.r2.cloudflarestorage.com",
            Self::MinIo => "http://localhost:9000",
            Self::Wasabi => "https://s3.wasabisys.com",
            Self::BackblazeB2 => "https://s3.us-west-004.backblazeb2.com",
            Self::DigitalOcean => "https://nyc3.digitaloceanspaces.com",
            Self::Custom => "https://s3.example.com",
        }
    }

    pub fn default_force_path_style(self) -> bool {
        matches!(self, Self::MinIo | Self::Custom)
    }

    pub fn common_regions(self) -> &'static [&'static str] {
        match self {
            Self::Aws => &[
                "us-east-1",
                "us-east-2",
                "us-west-2",
                "sa-east-1",
                "eu-west-1",
                "eu-central-1",
                "ap-southeast-1",
            ],
            Self::CloudflareR2 => &["auto", "wnam", "enam", "weur", "eeur", "apac"],
            Self::MinIo => &["us-east-1", "local"],
            Self::Wasabi => &[
                "us-east-1",
                "us-east-2",
                "us-west-1",
                "eu-central-1",
                "ap-northeast-1",
            ],
            Self::BackblazeB2 => &["us-west-004", "us-east-005", "eu-central-003"],
            Self::DigitalOcean => &["nyc3", "sfo3", "ams3", "sgp1", "fra1", "syd1"],
            Self::Custom => &["us-east-1", "auto"],
        }
    }
}

pub const ACCOUNT_COLOR_PRESETS: &[(&str, &str)] = &[
    ("Blue", "#3B82F6"),
    ("Cyan", "#06B6D4"),
    ("Teal", "#14B8A6"),
    ("Emerald", "#10B981"),
    ("Amber", "#F59E0B"),
    ("Orange", "#F97316"),
    ("Red", "#EF4444"),
    ("Pink", "#EC4899"),
    ("Purple", "#A855F7"),
    ("Indigo", "#6366F1"),
];

/// Picks the least-used color from [`ACCOUNT_COLOR_PRESETS`] so newly created
/// accounts automatically get visually distinct accents.
pub fn next_auto_color(existing: &[AccountConfig]) -> String {
    let mut best_hex = ACCOUNT_COLOR_PRESETS[0].1;
    let mut best_count = usize::MAX;
    for &(_, hex) in ACCOUNT_COLOR_PRESETS {
        let count = existing
            .iter()
            .filter(|a| {
                a.color
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(hex))
            })
            .count();
        if count < best_count {
            best_count = count;
            best_hex = hex;
            if count == 0 {
                break;
            }
        }
    }
    best_hex.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub provider: ProviderPreset,
    pub access_key_id: String,
    #[serde(skip)]
    pub secret_access_key: String,
    #[serde(skip)]
    pub session_token: Option<String>,
    #[serde(default = "default_region")]
    pub region: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default)]
    pub force_path_style: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

fn default_region() -> String {
    "us-east-1".to_string()
}

impl AccountConfig {
    pub fn new(
        name: impl Into<String>,
        provider: ProviderPreset,
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
        region: impl Into<String>,
        endpoint_url: Option<String>,
        force_path_style: bool,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            provider,
            access_key_id: access_key_id.into(),
            secret_access_key: secret_access_key.into(),
            session_token: None,
            region: region.into(),
            endpoint_url: endpoint_url.filter(|s| !s.trim().is_empty()),
            force_path_style,
            color: None,
        }
    }

    /// Used to detect whether a cached S3 client needs to be rebuilt.
    pub(crate) fn client_fingerprint(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.access_key_id,
            self.secret_access_key,
            self.session_token.as_deref().unwrap_or(""),
            self.region,
            self.endpoint_url.as_deref().unwrap_or(""),
            self.force_path_style
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferSettings {
    #[serde(default = "default_chunk_size")]
    pub chunk_size_bytes: u64,
    #[serde(default = "default_multipart_threshold")]
    pub multipart_threshold_bytes: u64,
    #[serde(default = "default_max_concurrent_parts")]
    pub max_concurrent_parts: usize,
    #[serde(default = "default_max_concurrent_transfers")]
    pub max_concurrent_transfers: usize,
    #[serde(default = "default_max_retries")]
    pub max_retries: usize,
}

fn default_chunk_size() -> u64 {
    8 * 1024 * 1024
}

fn default_multipart_threshold() -> u64 {
    16 * 1024 * 1024
}

fn default_max_concurrent_parts() -> usize {
    8
}

fn default_max_concurrent_transfers() -> usize {
    4
}

fn default_max_retries() -> usize {
    3
}

impl Default for TransferSettings {
    fn default() -> Self {
        Self {
            chunk_size_bytes: default_chunk_size(),
            multipart_threshold_bytes: default_multipart_threshold(),
            max_concurrent_parts: default_max_concurrent_parts(),
            max_concurrent_transfers: default_max_concurrent_transfers(),
            max_retries: default_max_retries(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub accounts: Vec<AccountConfig>,
    #[serde(default)]
    pub transfer: TransferSettings,
}

impl AppConfig {
    pub fn app_data_dir() -> Result<PathBuf> {
        let base = config_base_dir()
            .ok_or_else(|| S3FastError::Config("Could not determine config directory".into()))?;
        Ok(base.join("s3fast"))
    }

    pub fn config_path() -> Result<PathBuf> {
        Ok(Self::app_data_dir()?.join("accounts.json"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::config_path()?;
        Self::load_from(&path, true)
    }

    pub fn load_from(path: &Path, use_keyring: bool) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let mut config: Self = serde_json::from_str(&raw)
            .map_err(|err| S3FastError::Config(format!("Invalid config JSON: {err}")))?;

        if use_keyring {
            for acc in &mut config.accounts {
                if let Some(stored) = secrets::load_account_secrets(&acc.id) {
                    acc.secret_access_key = stored.secret_access_key;
                    acc.session_token = stored.session_token;
                } else {
                    tracing::warn!(
                        "Could not load keyring secret for account '{}' ({})",
                        acc.name,
                        acc.id
                    );
                }
            }
        }

        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path()?;
        self.save_to(&path, true)
    }

    pub fn save_to(&self, path: &Path, use_keyring: bool) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        if use_keyring {
            for acc in &self.accounts {
                secrets::store_account_secrets(
                    &acc.id,
                    &acc.secret_access_key,
                    acc.session_token.as_deref(),
                )?;
            }
        }

        let serialized = serde_json::to_string_pretty(self)
            .map_err(|err| S3FastError::Config(format!("Failed to serialize config: {err}")))?;
        let tmp_path = path.with_extension("json.tmp");
        std::fs::write(&tmp_path, serialized)?;
        restrict_file_permissions(&tmp_path);
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        std::fs::rename(&tmp_path, path)?;
        restrict_file_permissions(path);
        Ok(())
    }

    pub fn upsert_account(&mut self, account: AccountConfig) {
        if let Some(existing) = self.accounts.iter_mut().find(|a| a.id == account.id) {
            *existing = account;
        } else {
            self.accounts.push(account);
        }
    }

    pub fn remove_account(&mut self, account_id: &str) -> bool {
        let len_before = self.accounts.len();
        self.accounts.retain(|a| a.id != account_id);
        let removed = self.accounts.len() != len_before;
        if removed {
            secrets::delete_account_secrets(account_id);
        }
        removed
    }

    pub fn find_account(&self, account_id: &str) -> Option<&AccountConfig> {
        self.accounts.iter().find(|a| a.id == account_id)
    }
}

#[cfg(unix)]
fn restrict_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_file_permissions(_path: &Path) {}

fn config_base_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_config_roundtrip_and_crud() {
        let tmp_dir = std::env::temp_dir().join(format!("s3fast_cfg_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let path = tmp_dir.join("accounts.json");

        let mut cfg = AppConfig::default();
        let mut acc = AccountConfig::new(
            "Prod R2",
            ProviderPreset::CloudflareR2,
            "AKIA123",
            "SECRET456",
            "auto",
            Some("https://acct.r2.cloudflarestorage.com".into()),
            false,
        );
        acc.session_token = Some("TOKEN789".into());
        acc.color = Some("#3B82F6".into());
        let id = acc.id.clone();

        cfg.upsert_account(acc.clone());
        cfg.transfer.max_concurrent_transfers = 6;
        cfg.save_to(&path, false).unwrap();

        // Secrets must never be written to accounts.json on disk.
        let raw_json = std::fs::read_to_string(&path).unwrap();
        assert!(!raw_json.contains("SECRET456"));
        assert!(!raw_json.contains("TOKEN789"));

        let loaded = AppConfig::load_from(&path, false).unwrap();
        assert_eq!(loaded.accounts.len(), 1);
        assert_eq!(loaded.accounts[0].id, acc.id);
        assert_eq!(loaded.accounts[0].name, acc.name);
        assert_eq!(loaded.accounts[0].provider, acc.provider);
        assert_eq!(loaded.accounts[0].access_key_id, acc.access_key_id);
        assert!(loaded.accounts[0].secret_access_key.is_empty());
        assert!(loaded.accounts[0].session_token.is_none());
        assert_eq!(loaded.accounts[0].region, acc.region);
        assert_eq!(loaded.accounts[0].endpoint_url, acc.endpoint_url);
        assert_eq!(loaded.accounts[0].color, acc.color);
        assert_eq!(loaded.transfer.max_concurrent_transfers, 6);

        let mut updated = loaded;
        assert!(updated.find_account(&id).is_some());
        assert!(updated.remove_account(&id));
        assert!(updated.find_account(&id).is_none());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn save_with_keyring_errors_when_keyring_unavailable() {
        let tmp_dir = std::env::temp_dir().join(format!("s3fast_cfg_kr_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let path = tmp_dir.join("accounts.json");

        let mut cfg = AppConfig::default();
        cfg.upsert_account(AccountConfig::new(
            "Test",
            ProviderPreset::Aws,
            "AKIA123",
            "SECRET456",
            "us-east-1",
            None,
            false,
        ));

        let res = cfg.save_to(&path, true);
        assert!(res.is_err());
        assert!(!path.exists());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn provider_presets_defaults() {
        assert_eq!(ProviderPreset::Aws.default_region(), "us-east-1");
        assert!(!ProviderPreset::Aws.default_force_path_style());
        assert!(ProviderPreset::MinIo.default_force_path_style());
        assert_eq!(ProviderPreset::CloudflareR2.default_region(), "auto");
    }
}
