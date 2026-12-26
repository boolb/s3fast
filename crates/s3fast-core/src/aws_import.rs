use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::accounts::{AccountConfig, ProviderPreset};
use crate::error::Result;

#[derive(Debug, Default)]
struct RawProfile {
    access_key_id: Option<String>,
    secret_access_key: Option<String>,
    session_token: Option<String>,
    region: Option<String>,
    endpoint_url: Option<String>,
    addressing_style: Option<String>,
}

/// Structured credentials extracted from clipboard text (env vars, INI, CSV, STS JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedCredentials {
    pub name: Option<String>,
    pub provider: Option<ProviderPreset>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub session_token: Option<String>,
    pub region: Option<String>,
    pub endpoint_url: Option<String>,
    pub force_path_style: Option<bool>,
}

impl ParsedCredentials {
    pub fn filled_field_count(&self) -> usize {
        [
            self.name.is_some(),
            self.access_key_id.is_some(),
            self.secret_access_key.is_some(),
            self.session_token.is_some(),
            self.region.is_some(),
            self.endpoint_url.is_some(),
        ]
        .into_iter()
        .filter(|&b| b)
        .count()
    }

    pub fn has_any_useful_field(&self) -> bool {
        self.access_key_id.is_some()
            || self.secret_access_key.is_some()
            || self.session_token.is_some()
            || self.endpoint_url.is_some()
    }
}

/// Infers provider, optional region, and default path-style flag from an endpoint URL or host.
pub fn infer_from_endpoint(endpoint: &str) -> (ProviderPreset, Option<String>, bool) {
    let trimmed = endpoint.trim();
    let lower = trimmed.to_ascii_lowercase();
    let host = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");

    if host.contains("r2.cloudflarestorage.com") {
        return (ProviderPreset::CloudflareR2, Some("auto".into()), false);
    }
    if host.contains("wasabisys.com") {
        // e.g. s3.eu-central-1.wasabisys.com or s3.wasabisys.com
        let parts: Vec<&str> = host.split('.').collect();
        let region = if parts.len() >= 4 && parts[0] == "s3" {
            Some(parts[1].to_string())
        } else {
            Some("us-east-1".into())
        };
        return (ProviderPreset::Wasabi, region, false);
    }
    if host.contains("backblazeb2.com") {
        // e.g. s3.us-west-004.backblazeb2.com
        let parts: Vec<&str> = host.split('.').collect();
        let region = if parts.len() >= 4 && parts[0] == "s3" {
            Some(parts[1].to_string())
        } else {
            None
        };
        return (ProviderPreset::BackblazeB2, region, false);
    }
    if host.contains("digitaloceanspaces.com") {
        // e.g. nyc3.digitaloceanspaces.com
        let parts: Vec<&str> = host.split('.').collect();
        let region = if parts.len() >= 3 {
            Some(parts[0].to_string())
        } else {
            None
        };
        return (ProviderPreset::DigitalOcean, region, false);
    }
    if host.contains("amazonaws.com") {
        // e.g. s3.sa-east-1.amazonaws.com or s3-us-west-2.amazonaws.com
        let parts: Vec<&str> = host.split('.').collect();
        let region = if parts.len() >= 4 && parts[0] == "s3" {
            Some(parts[1].to_string())
        } else if let Some(rest) = parts.first().and_then(|p| p.strip_prefix("s3-")) {
            (!rest.is_empty() && rest != "accelerate").then(|| rest.to_string())
        } else {
            None
        };
        return (ProviderPreset::Aws, region, false);
    }
    if host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host.starts_with("192.168.")
        || host.starts_with("10.")
        || host.contains("minio")
    {
        return (ProviderPreset::MinIo, None, true);
    }

    (ProviderPreset::Custom, None, true)
}

/// Normalizes a user-supplied endpoint string according to the selected provider.
///
/// For Cloudflare R2, entering a bare Account ID (e.g. `a1b2c3d4...`) expands to
/// `https://<account-id>.r2.cloudflarestorage.com`.
pub fn normalize_endpoint(provider: ProviderPreset, raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }

    if provider == ProviderPreset::CloudflareR2
        && !trimmed.contains("://")
        && !trimmed.contains('.')
        && !trimmed.contains('/')
        && !trimmed.contains(':')
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Some(format!("https://{trimmed}.r2.cloudflarestorage.com"));
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(trimmed.to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    let is_local = lower.starts_with("localhost")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("192.168.")
        || lower.starts_with("10.");
    if is_local {
        Some(format!("http://{trimmed}"))
    } else {
        Some(format!("https://{trimmed}"))
    }
}

/// Parses credentials pasted from clipboard in common formats:
/// - AWS SSO / STS / `.env` (`export AWS_...`, `$Env:AWS_...`, `SET AWS_...`, `KEY=VALUE`)
/// - INI blocks (`[profile]`, `aws_access_key_id = ...`)
/// - STS JSON (`{"AccessKeyId": "...", "SecretAccessKey": "...", ...}`)
/// - AWS IAM CSV (`Access key ID,Secret access key\nAKIA...,secret...`)
pub fn parse_pasted_credentials(text: &str) -> Option<ParsedCredentials> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return None;
    }

    // 1. JSON (AWS STS assume-role / get-session-token / custom JSON)
    if trimmed.starts_with('{')
        && let Some(parsed) = parse_json_credentials(trimmed)
        && parsed.has_any_useful_field()
    {
        return Some(finalize_parsed(parsed));
    }

    // 2. Key=Value / Shell exports / PowerShell / CMD / INI
    let mut kv_parsed = parse_kv_and_ini_credentials(trimmed);
    if kv_parsed.has_any_useful_field() {
        return Some(finalize_parsed(kv_parsed));
    }

    // 3. CSV (AWS IAM *_accessKeys.csv or pasted row)
    let csv_accounts = parse_aws_iam_csv_str(trimmed, None);
    if let Some(first) = csv_accounts.into_iter().next() {
        kv_parsed.name = (!first.name.is_empty()).then_some(first.name);
        kv_parsed.access_key_id = Some(first.access_key_id);
        kv_parsed.secret_access_key = Some(first.secret_access_key);
        return Some(finalize_parsed(kv_parsed));
    }

    None
}

fn finalize_parsed(mut parsed: ParsedCredentials) -> ParsedCredentials {
    if let Some(ep) = parsed.endpoint_url.clone() {
        let (inferred_provider, inferred_region, inferred_path) = infer_from_endpoint(&ep);
        if parsed.provider.is_none() {
            parsed.provider = Some(inferred_provider);
        }
        if parsed.region.is_none() {
            parsed.region = inferred_region;
        }
        if parsed.force_path_style.is_none() {
            parsed.force_path_style = Some(inferred_path);
        }
        if let Some(prov) = parsed.provider {
            parsed.endpoint_url = normalize_endpoint(prov, &ep);
        }
    }
    parsed
}

fn parse_json_credentials(text: &str) -> Option<ParsedCredentials> {
    let val: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = val
        .get("Credentials")
        .and_then(|c| c.as_object())
        .or_else(|| val.as_object())?;

    let pick = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(s) = obj.get(k).and_then(|v| v.as_str()) {
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
        None
    };

    Some(ParsedCredentials {
        name: pick(&["name", "Name", "profile", "Profile"]),
        provider: None,
        access_key_id: pick(&[
            "AccessKeyId",
            "access_key_id",
            "accessKeyId",
            "AWS_ACCESS_KEY_ID",
        ]),
        secret_access_key: pick(&[
            "SecretAccessKey",
            "secret_access_key",
            "secretAccessKey",
            "AWS_SECRET_ACCESS_KEY",
        ]),
        session_token: pick(&[
            "SessionToken",
            "session_token",
            "sessionToken",
            "AWS_SESSION_TOKEN",
        ]),
        region: pick(&["Region", "region", "AWS_REGION", "AWS_DEFAULT_REGION"]),
        endpoint_url: pick(&[
            "Endpoint",
            "endpoint",
            "endpoint_url",
            "endpointUrl",
            "AWS_ENDPOINT_URL",
        ]),
        force_path_style: obj
            .get("force_path_style")
            .or_else(|| obj.get("forcePathStyle"))
            .and_then(|v| v.as_bool()),
    })
}

fn parse_kv_and_ini_credentials(text: &str) -> ParsedCredentials {
    let mut parsed = ParsedCredentials::default();

    for raw_line in text.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            let normalized = section.strip_prefix("profile ").unwrap_or(section).trim();
            if !normalized.is_empty() && parsed.name.is_none() {
                parsed.name = Some(normalized.to_string());
            }
            continue;
        }

        // Strip shell / PowerShell / CMD prefixes
        if let Some(rest) = line.strip_prefix("export ") {
            line = rest.trim();
        } else if let Some(rest) = strip_prefix_ignore_ascii_case(line, "set ") {
            line = rest.trim();
        } else if let Some(rest) = strip_prefix_ignore_ascii_case(line, "$env:") {
            line = rest.trim();
        }

        let Some((raw_key, raw_val)) = line.split_once('=').or_else(|| {
            // Also accept "Key: Value" pasted from dashboards (only when key has no spaces/URLs)
            let (k, v) = line.split_once(':')?;
            if v.starts_with("//") {
                return None;
            }
            Some((k, v))
        }) else {
            continue;
        };

        let key = raw_key
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_ascii_lowercase()
            .replace(['-', ' '], "_");
        let val = unquote_value(raw_val);
        if val.is_empty() {
            continue;
        }

        match key.as_str() {
            "aws_access_key_id" | "access_key_id" | "access_key" | "s3_access_key"
            | "s3_access_key_id" | "r2_access_key_id" | "minio_root_user" | "minio_access_key" => {
                parsed.access_key_id = Some(val);
            }
            "aws_secret_access_key"
            | "secret_access_key"
            | "secret_key"
            | "s3_secret_key"
            | "s3_secret_access_key"
            | "r2_secret_access_key"
            | "minio_root_password"
            | "minio_secret_key" => {
                parsed.secret_access_key = Some(val);
            }
            "aws_session_token" | "session_token" | "aws_security_token" => {
                parsed.session_token = Some(val);
            }
            "aws_region" | "aws_default_region" | "region" | "s3_region" => {
                parsed.region = Some(val);
            }
            "aws_endpoint_url"
            | "aws_endpoint_url_s3"
            | "endpoint_url"
            | "endpoint"
            | "s3_endpoint"
            | "s3_endpoint_url"
            | "r2_endpoint" => {
                parsed.endpoint_url = Some(val);
            }
            "addressing_style" => {
                parsed.force_path_style = Some(val.eq_ignore_ascii_case("path"));
            }
            "force_path_style" | "s3_force_path_style" => {
                parsed.force_path_style = Some(matches!(
                    val.to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes"
                ));
            }
            _ => {}
        }
    }

    parsed
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn unquote_value(raw: &str) -> String {
    let s = raw.trim().trim_end_matches(';').trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return s[1..s.len() - 1].trim().to_string();
    }
    s.to_string()
}

/// Discovers usable profiles from `~/.aws/credentials` and `~/.aws/config`.
pub fn discover_aws_profiles() -> Result<Vec<AccountConfig>> {
    let Some(home) = home_dir() else {
        return Ok(Vec::new());
    };
    discover_aws_profiles_in(&home.join(".aws"))
}

/// Discovers usable profiles from a specific AWS config directory (testable).
pub fn discover_aws_profiles_in(aws_dir: &Path) -> Result<Vec<AccountConfig>> {
    let mut profiles: BTreeMap<String, RawProfile> = BTreeMap::new();

    let creds_path = aws_dir.join("credentials");
    if creds_path.exists() {
        parse_ini_file(&creds_path, false, &mut profiles)?;
    }

    let config_path = aws_dir.join("config");
    if config_path.exists() {
        parse_ini_file(&config_path, true, &mut profiles)?;
    }

    let mut accounts = Vec::new();
    for (name, raw) in profiles {
        let (Some(ak), Some(sk)) = (raw.access_key_id, raw.secret_access_key) else {
            continue;
        };
        if ak.trim().is_empty() || sk.trim().is_empty() {
            continue;
        }
        let endpoint = raw.endpoint_url.filter(|s| !s.trim().is_empty());
        let (provider, ep_region, ep_path) = endpoint
            .as_deref()
            .map(infer_from_endpoint)
            .unwrap_or((ProviderPreset::Aws, None, false));
        let region = raw
            .region
            .filter(|s| !s.trim().is_empty())
            .or(ep_region)
            .unwrap_or_else(|| provider.default_region().to_string());
        let force_path_style = raw
            .addressing_style
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("path"))
            || ep_path
            || provider.default_force_path_style();

        let mut account = AccountConfig::new(
            format!("aws:{name}"),
            provider,
            ak,
            sk,
            region,
            endpoint,
            force_path_style,
        );
        account.session_token = raw.session_token.filter(|s| !s.trim().is_empty());
        accounts.push(account);
    }

    Ok(accounts)
}

/// Imports accounts from an AWS IAM `*_accessKeys.csv` file.
pub fn import_aws_iam_csv(path: &Path) -> Result<Vec<AccountConfig>> {
    let content = std::fs::read_to_string(path)?;
    let fallback_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| {
            s.trim_end_matches("_accessKeys")
                .trim_end_matches("-accessKeys")
                .trim_end_matches("_credentials")
                .to_string()
        })
        .filter(|s| !s.is_empty());
    Ok(parse_aws_iam_csv_str(&content, fallback_name.as_deref()))
}

/// Parses AWS IAM CSV text (2-col, 3-col, or 5-col IAM credentials export).
pub fn parse_aws_iam_csv_str(content: &str, fallback_name: Option<&str>) -> Vec<AccountConfig> {
    let clean = content.trim_start_matches('\u{feff}');
    let mut lines = clean
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .peekable();

    let Some(first_line) = lines.peek().copied() else {
        return Vec::new();
    };
    let first_cols = split_csv_line(first_line);

    let mut ak_col: Option<usize> = None;
    let mut sk_col: Option<usize> = None;
    let mut name_col: Option<usize> = None;

    let mut is_header = false;
    for (ix, col) in first_cols.iter().enumerate() {
        let norm = col.trim().to_ascii_lowercase().replace([' ', '-', '_'], "");
        if norm == "accesskeyid" || norm == "awsaccesskeyid" {
            ak_col = Some(ix);
            is_header = true;
        } else if norm == "secretaccesskey" || norm == "awssecretaccesskey" {
            sk_col = Some(ix);
            is_header = true;
        } else if norm == "username" || norm == "name" || norm == "accountname" {
            name_col = Some(ix);
        }
    }

    if is_header {
        lines.next();
    } else if first_cols.len() == 2 && looks_like_access_key(&first_cols[0]) {
        ak_col = Some(0);
        sk_col = Some(1);
    } else if first_cols.len() >= 3 && looks_like_access_key(&first_cols[1]) {
        name_col = Some(0);
        ak_col = Some(1);
        sk_col = Some(2);
    } else {
        return Vec::new();
    }

    let (Some(ak_i), Some(sk_i)) = (ak_col, sk_col) else {
        return Vec::new();
    };

    let mut accounts = Vec::new();
    for (idx, line) in lines.enumerate() {
        let cols = split_csv_line(line);
        let Some(ak) = cols.get(ak_i).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(sk) = cols.get(sk_i).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let name = name_col
            .and_then(|ni| cols.get(ni))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                fallback_name.map(|base| {
                    if idx == 0 {
                        base.to_string()
                    } else {
                        format!("{base}-{}", idx + 1)
                    }
                })
            })
            .unwrap_or_else(|| {
                let prefix: String = ak.chars().take(8).collect();
                format!("AWS ({prefix})")
            });

        accounts.push(AccountConfig::new(
            name,
            ProviderPreset::Aws,
            ak,
            sk,
            ProviderPreset::Aws.default_region(),
            None,
            false,
        ));
    }

    accounts
}

fn looks_like_access_key(s: &str) -> bool {
    let t = s.trim();
    t.len() >= 16
        && t.len() <= 128
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && (t.starts_with("AKIA") || t.starts_with("ASIA") || t.len() >= 20)
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if (c == ',' || c == ';') && !in_quotes {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(cur.trim().to_string());
    out
}

/// Discovers S3 remotes from the local `rclone.conf` file.
pub fn discover_rclone_profiles() -> Result<Vec<AccountConfig>> {
    let mut candidates = Vec::new();
    if let Some(env_path) = std::env::var_os("RCLONE_CONFIG") {
        candidates.push(PathBuf::from(env_path));
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        candidates.push(PathBuf::from(appdata).join("rclone").join("rclone.conf"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        candidates.push(PathBuf::from(xdg).join("rclone").join("rclone.conf"));
    }
    if let Some(home) = home_dir() {
        candidates.push(home.join(".config").join("rclone").join("rclone.conf"));
        candidates.push(home.join(".rclone.conf"));
    }

    for path in candidates {
        if path.is_file() {
            return import_rclone_config(&path);
        }
    }
    Ok(Vec::new())
}

/// Imports S3 remotes (`type = s3`) from an `rclone.conf` file.
pub fn import_rclone_config(path: &Path) -> Result<Vec<AccountConfig>> {
    let content = std::fs::read_to_string(path)?;
    Ok(parse_rclone_config_str(&content))
}

fn parse_rclone_config_str(content: &str) -> Vec<AccountConfig> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].trim().to_string();
            sections.entry(name.clone()).or_default();
            current = Some(name);
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let Some(sec) = current.as_deref() else {
            continue;
        };
        sections
            .entry(sec.to_string())
            .or_default()
            .insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
    }

    let mut accounts = Vec::new();
    for (name, map) in sections {
        if !map
            .get("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("s3"))
        {
            continue;
        }
        let Some(ak) = map.get("access_key_id").filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(sk) = map.get("secret_access_key").filter(|s| !s.is_empty()) else {
            continue;
        };

        let raw_endpoint = map
            .get("endpoint")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let provider_hint = map.get("provider").map(|s| s.to_ascii_lowercase());
        let (inferred_prov, ep_region, ep_path) = raw_endpoint
            .as_deref()
            .map(infer_from_endpoint)
            .unwrap_or((ProviderPreset::Aws, None, false));

        let provider = match provider_hint.as_deref() {
            Some("aws") => ProviderPreset::Aws,
            Some("cloudflare") => ProviderPreset::CloudflareR2,
            Some("minio") => ProviderPreset::MinIo,
            Some("wasabi") => ProviderPreset::Wasabi,
            Some("digitalocean") => ProviderPreset::DigitalOcean,
            Some("backblaze") => ProviderPreset::BackblazeB2,
            _ => inferred_prov,
        };

        let endpoint = raw_endpoint
            .as_deref()
            .and_then(|ep| normalize_endpoint(provider, ep));
        let region = map
            .get("region")
            .filter(|s| !s.is_empty())
            .cloned()
            .or(ep_region)
            .unwrap_or_else(|| provider.default_region().to_string());
        let force_path_style = map
            .get("force_path_style")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1"))
            .unwrap_or_else(|| ep_path || provider.default_force_path_style());

        let mut account = AccountConfig::new(
            format!("rclone:{name}"),
            provider,
            ak.clone(),
            sk.clone(),
            region,
            endpoint,
            force_path_style,
        );
        account.session_token = map.get("session_token").filter(|s| !s.is_empty()).cloned();
        accounts.push(account);
    }

    accounts
}

/// Discovers S3 sessions from local WinSCP storage (`.ini` files or Windows Registry).
pub fn discover_winscp_profiles() -> Result<Vec<AccountConfig>> {
    #[cfg(target_os = "windows")]
    {
        let mut accounts = Vec::new();
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let p = PathBuf::from(&appdata).join("WinSCP.ini");
            if p.is_file()
                && let Ok(found) = import_winscp_ini(&p)
            {
                accounts.extend(found);
            }
            let p2 = PathBuf::from(&appdata).join("WinSCP").join("WinSCP.ini");
            if p2.is_file()
                && let Ok(found) = import_winscp_ini(&p2)
            {
                accounts.extend(found);
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let p = PathBuf::from(local)
                .join("Programs")
                .join("WinSCP")
                .join("WinSCP.ini");
            if p.is_file()
                && let Ok(found) = import_winscp_ini(&p)
            {
                accounts.extend(found);
            }
        }
        if accounts.is_empty() {
            accounts.extend(discover_winscp_registry_sessions());
        }
        Ok(accounts)
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(Vec::new())
    }
}

/// Imports S3 sessions (`FSProtocol=8`) from a WinSCP `.ini` file.
pub fn import_winscp_ini(path: &Path) -> Result<Vec<AccountConfig>> {
    let content = std::fs::read_to_string(path)?;
    Ok(parse_winscp_ini_str(&content))
}

fn parse_winscp_ini_str(content: &str) -> Vec<AccountConfig> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            if let Some(session_name) = strip_prefix_ignore_ascii_case(section, "Sessions\\") {
                let decoded = percent_decode(session_name);
                sections.entry(decoded.clone()).or_default();
                current = Some(decoded);
            } else {
                current = None;
            }
            continue;
        }
        let Some(sec) = current.as_deref() else {
            continue;
        };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        sections
            .entry(sec.to_string())
            .or_default()
            .insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
    }

    build_winscp_accounts(sections)
}

fn build_winscp_accounts(
    sections: BTreeMap<String, BTreeMap<String, String>>,
) -> Vec<AccountConfig> {
    let mut accounts = Vec::new();

    for (name, map) in sections {
        // WinSCP uses FSProtocol=8 for Amazon S3
        let is_s3 = map
            .get("fsprotocol")
            .is_some_and(|v| v == "8" || v == "0x8");
        if !is_s3 {
            continue;
        }
        let host = map
            .get("hostname")
            .map(|s| percent_decode(s))
            .unwrap_or_default();
        let ak = map
            .get("username")
            .map(|s| percent_decode(s))
            .unwrap_or_default();
        let enc_pw = map.get("password").cloned().unwrap_or_default();
        if ak.is_empty() || enc_pw.is_empty() {
            continue;
        }
        let Some(sk) = decrypt_winscp_password(&ak, &host, &enc_pw) else {
            continue;
        };
        if sk.is_empty() {
            continue;
        }

        let port = map
            .get("portnumber")
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|&p| p != 443 && p != 0);
        let raw_host = match (host.is_empty(), port) {
            (true, _) => None,
            (false, Some(p)) if !host.contains(':') => Some(format!("{host}:{p}")),
            (false, _) => Some(host.clone()),
        };

        let (provider, ep_region, ep_path) = raw_host
            .as_deref()
            .map(infer_from_endpoint)
            .unwrap_or((ProviderPreset::Aws, None, false));
        let endpoint = if provider == ProviderPreset::Aws {
            None
        } else {
            raw_host
                .as_deref()
                .and_then(|h| normalize_endpoint(provider, h))
        };
        let region = map
            .get("s3region")
            .or_else(|| map.get("region"))
            .map(|s| percent_decode(s))
            .filter(|s| !s.is_empty())
            .or(ep_region)
            .unwrap_or_else(|| provider.default_region().to_string());
        let force_path_style = map
            .get("s3urlstyle")
            .map(|v| v == "1" || v == "0x1")
            .unwrap_or_else(|| ep_path || provider.default_force_path_style());

        accounts.push(AccountConfig::new(
            format!("winscp:{name}"),
            provider,
            ak,
            sk,
            region,
            endpoint,
            force_path_style,
        ));
    }

    accounts
}

#[cfg(target_os = "windows")]
fn discover_winscp_registry_sessions() -> Vec<AccountConfig> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let output = match std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Martin Prikryl\WinSCP 2\Sessions",
            "/s",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return Vec::new(),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current: Option<String> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(pos) = line.find(r"\Sessions\") {
            let sess = &line[pos + r"\Sessions\".len()..];
            if !sess.is_empty() && !sess.eq_ignore_ascii_case("Default%20Settings") {
                let decoded = percent_decode(sess);
                sections.entry(decoded.clone()).or_default();
                current = Some(decoded);
            } else {
                current = None;
            }
            continue;
        }
        let Some(sec) = current.as_deref() else {
            continue;
        };
        let parts: Vec<&str> = line.splitn(3, "    ").filter(|s| !s.is_empty()).collect();
        if parts.len() == 3 {
            let key = parts[0].trim().to_ascii_lowercase();
            let val = parts[2].trim().to_string();
            sections
                .entry(sec.to_string())
                .or_default()
                .insert(key, val);
        }
    }

    build_winscp_accounts(sections)
}

/// Decodes WinSCP's standard hex-obfuscated password format (`PW_MAGIC = 0xA3`).
pub(crate) fn decrypt_winscp_password(
    username: &str,
    hostname: &str,
    hex_pw: &str,
) -> Option<String> {
    let bytes = hex::decode(hex_pw.trim()).ok()?;
    let mut idx = 0usize;
    let next_byte = |idx: &mut usize| -> Option<u8> {
        let b = *bytes.get(*idx)?;
        *idx += 1;
        Some(!(b ^ 0xA3))
    };

    let flag = next_byte(&mut idx)?;
    let length = if flag == 0xFF {
        let _ver = next_byte(&mut idx)?;
        next_byte(&mut idx)? as usize
    } else {
        flag as usize
    };
    let trash_len = next_byte(&mut idx)? as usize;
    for _ in 0..trash_len {
        next_byte(&mut idx)?;
    }
    let mut plain = Vec::with_capacity(length);
    for _ in 0..length {
        plain.push(next_byte(&mut idx)?);
    }
    let combined = String::from_utf8(plain).ok()?;
    let key_prefix = format!("{username}{hostname}");
    Some(
        combined
            .strip_prefix(&key_prefix)
            .unwrap_or(&combined)
            .to_string(),
    )
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_ini_file(
    path: &Path,
    is_aws_config: bool,
    profiles: &mut BTreeMap<String, RawProfile>,
) -> Result<()> {
    let content = std::fs::read_to_string(path)?;
    let mut current_section: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            let normalized = if is_aws_config {
                section.strip_prefix("profile ").unwrap_or(section).trim()
            } else {
                section
            };
            current_section = Some(normalized.to_string());
            profiles.entry(normalized.to_string()).or_default();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let Some(section) = current_section.as_deref() else {
            continue;
        };
        let profile = profiles.entry(section.to_string()).or_default();
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().to_string();

        match key.as_str() {
            "aws_access_key_id" => profile.access_key_id = Some(val),
            "aws_secret_access_key" => profile.secret_access_key = Some(val),
            "aws_session_token" => profile.session_token = Some(val),
            "region" => profile.region = Some(val),
            "endpoint_url" => profile.endpoint_url = Some(val),
            "addressing_style" => profile.addressing_style = Some(val),
            _ => {}
        }
    }

    Ok(())
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn encrypt_winscp_password(username: &str, hostname: &str, password: &str) -> String {
        let enc = |b: u8| -> u8 { (!b) ^ 0xA3 };
        let combined = format!("{username}{hostname}{password}");
        let combined_bytes = combined.as_bytes();
        let mut raw = vec![
            enc(0xFF),
            enc(0x00),
            enc(combined_bytes.len() as u8),
            enc(2), // 2 trash bytes
            enc(0x41),
            enc(0x42),
        ];
        for &b in combined_bytes {
            raw.push(enc(b));
        }
        hex::encode_upper(raw)
    }

    #[test]
    fn discovers_profiles_and_infers_providers_from_ini() {
        let tmp_dir = std::env::temp_dir().join(format!("s3fast_aws_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();

        std::fs::write(
            tmp_dir.join("credentials"),
            r#"
# comment
[default]
aws_access_key_id = AKIA_DEFAULT
aws_secret_access_key = SECRET_DEFAULT

[r2prod]
aws_access_key_id = AKIA_R2
aws_secret_access_key = SECRET_R2
aws_session_token = TOK_123

[incomplete]
aws_access_key_id = ONLY_KEY
"#,
        )
        .unwrap();

        std::fs::write(
            tmp_dir.join("config"),
            r#"
[default]
region = sa-east-1

[profile r2prod]
region = auto
endpoint_url = https://abc.r2.cloudflarestorage.com
addressing_style = path
"#,
        )
        .unwrap();

        let accounts = discover_aws_profiles_in(&tmp_dir).unwrap();
        assert_eq!(accounts.len(), 2);

        let def = accounts.iter().find(|a| a.name == "aws:default").unwrap();
        assert_eq!(def.provider, ProviderPreset::Aws);
        assert_eq!(def.region, "sa-east-1");
        assert!(!def.force_path_style);

        let r2 = accounts.iter().find(|a| a.name == "aws:r2prod").unwrap();
        assert_eq!(r2.provider, ProviderPreset::CloudflareR2);
        assert_eq!(r2.region, "auto");
        assert!(r2.force_path_style);
        assert_eq!(r2.session_token.as_deref(), Some("TOK_123"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn smart_paste_parses_env_powershell_json_and_csv() {
        let ps = r#"
$Env:AWS_ACCESS_KEY_ID="ASIATEST1234567890"
$Env:AWS_SECRET_ACCESS_KEY="secret/key+value"
$Env:AWS_SESSION_TOKEN="tok_abc"
$Env:AWS_REGION="sa-east-1"
"#;
        let parsed = parse_pasted_credentials(ps).unwrap();
        assert_eq!(parsed.access_key_id.as_deref(), Some("ASIATEST1234567890"));
        assert_eq!(
            parsed.secret_access_key.as_deref(),
            Some("secret/key+value")
        );
        assert_eq!(parsed.session_token.as_deref(), Some("tok_abc"));
        assert_eq!(parsed.region.as_deref(), Some("sa-east-1"));

        let r2_env = r#"
export AWS_ACCESS_KEY_ID=r2key123
export AWS_SECRET_ACCESS_KEY=r2secret456
export AWS_ENDPOINT_URL=https://acc999.r2.cloudflarestorage.com
"#;
        let parsed_r2 = parse_pasted_credentials(r2_env).unwrap();
        assert_eq!(parsed_r2.provider, Some(ProviderPreset::CloudflareR2));
        assert_eq!(parsed_r2.region.as_deref(), Some("auto"));

        let sts_json = r#"{"Credentials":{"AccessKeyId":"ASIAJSON","SecretAccessKey":"SECJSON","SessionToken":"TOKJSON"}}"#;
        let parsed_json = parse_pasted_credentials(sts_json).unwrap();
        assert_eq!(parsed_json.access_key_id.as_deref(), Some("ASIAJSON"));
        assert_eq!(parsed_json.secret_access_key.as_deref(), Some("SECJSON"));
        assert_eq!(parsed_json.session_token.as_deref(), Some("TOKJSON"));

        let csv = "Access key ID,Secret access key\nAKIA1234567890ABCDEF,MySecretKey123";
        let parsed_csv = parse_pasted_credentials(csv).unwrap();
        assert_eq!(
            parsed_csv.access_key_id.as_deref(),
            Some("AKIA1234567890ABCDEF")
        );
        assert_eq!(
            parsed_csv.secret_access_key.as_deref(),
            Some("MySecretKey123")
        );
    }

    #[test]
    fn normalizes_r2_account_id_and_infers_endpoint_regions() {
        assert_eq!(
            normalize_endpoint(ProviderPreset::CloudflareR2, "a1b2c3d4e5f6").as_deref(),
            Some("https://a1b2c3d4e5f6.r2.cloudflarestorage.com")
        );
        assert_eq!(
            normalize_endpoint(ProviderPreset::MinIo, "localhost:9000").as_deref(),
            Some("http://localhost:9000")
        );
        assert_eq!(
            infer_from_endpoint("https://s3.eu-central-1.wasabisys.com"),
            (ProviderPreset::Wasabi, Some("eu-central-1".into()), false)
        );
        assert_eq!(
            infer_from_endpoint("https://nyc3.digitaloceanspaces.com"),
            (ProviderPreset::DigitalOcean, Some("nyc3".into()), false)
        );
    }

    #[test]
    fn parses_rclone_s3_and_winscp_s3_sessions() {
        let rclone = r#"
[gdrive]
type = drive
token = abc

[my_r2]
type = s3
provider = Cloudflare
access_key_id = R2KEY
secret_access_key = R2SEC
endpoint = https://acct.r2.cloudflarestorage.com

[local_minio]
type = s3
provider = Minio
access_key_id = minioadmin
secret_access_key = minioadmin
endpoint = localhost:9000
"#;
        let rc_accounts = parse_rclone_config_str(rclone);
        assert_eq!(rc_accounts.len(), 2);
        let r2 = rc_accounts
            .iter()
            .find(|a| a.name == "rclone:my_r2")
            .unwrap();
        assert_eq!(r2.provider, ProviderPreset::CloudflareR2);
        assert_eq!(r2.region, "auto");
        let minio = rc_accounts
            .iter()
            .find(|a| a.name == "rclone:local_minio")
            .unwrap();
        assert_eq!(minio.provider, ProviderPreset::MinIo);
        assert!(minio.force_path_style);
        assert_eq!(minio.endpoint_url.as_deref(), Some("http://localhost:9000"));

        let enc =
            encrypt_winscp_password("AKIAWINSCP", "s3.sa-east-1.amazonaws.com", "MySuperSecret!");
        let winscp = format!(
            "[Sessions\\Prod%20Backup]\nHostName=s3.sa-east-1.amazonaws.com\nFSProtocol=8\nUserName=AKIAWINSCP\nPassword={enc}\n\n[Sessions\\SftpServer]\nHostName=example.com\nFSProtocol=0\nUserName=root\n"
        );
        let ws_accounts = parse_winscp_ini_str(&winscp);
        assert_eq!(ws_accounts.len(), 1);
        assert_eq!(ws_accounts[0].name, "winscp:Prod Backup");
        assert_eq!(ws_accounts[0].access_key_id, "AKIAWINSCP");
        assert_eq!(ws_accounts[0].secret_access_key, "MySuperSecret!");
        assert_eq!(ws_accounts[0].region, "sa-east-1");
    }
}
