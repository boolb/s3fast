use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::accounts::AppConfig;
use crate::error::{Result, S3FastError};

const DEFAULT_REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub release_url: String,
    pub release_notes: String,
    pub published_at: Option<String>,
    pub asset_name: Option<String>,
    pub asset_download_url: Option<String>,
    pub asset_size: Option<u64>,
    pub checksums_url: Option<String>,
}

#[derive(Debug, Clone)]
pub enum UpdateCheckResult {
    UpToDate {
        current_version: String,
        latest_version: String,
    },
    Available(UpdateInfo),
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Extracts `"owner/repo"` from a GitHub repository URL.
pub fn parse_github_repo_slug(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("git@github.com:"))?;
    let cleaned = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = cleaned.split('/').filter(|s| !s.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

/// Resolves the target GitHub `"owner/repo"` slug from `S3FAST_UPDATE_REPO` or `Cargo.toml`.
pub fn configured_repo_slug() -> Option<String> {
    if let Ok(env_slug) = std::env::var("S3FAST_UPDATE_REPO") {
        let trimmed = env_slug.trim();
        if !trimmed.is_empty() {
            return parse_github_repo_slug(trimmed).or_else(|| Some(trimmed.to_string()));
        }
    }
    let slug = parse_github_repo_slug(DEFAULT_REPO_URL)?;
    if slug.starts_with("your-username/") {
        return None;
    }
    Some(slug)
}

/// Expected archive asset filename for the current OS & architecture (matches `release.yml`).
pub fn expected_asset_name() -> &'static str {
    expected_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

pub fn expected_asset_name_for(os: &str, arch: &str) -> &'static str {
    match (os, arch) {
        ("windows", _) => "s3fast-windows-x86_64.zip",
        ("linux", "aarch64") => "s3fast-linux-aarch64.tar.gz",
        ("linux", _) => "s3fast-linux-x86_64.tar.gz",
        ("macos", "aarch64") => "s3fast-macos-arm64.tar.gz",
        ("macos", _) => "s3fast-macos-x86_64.tar.gz",
        _ => "s3fast-linux-x86_64.tar.gz",
    }
}

pub fn is_newer_version(current: &str, latest_tag: &str) -> Result<(bool, String)> {
    let cur_clean = current.trim().trim_start_matches('v');
    let lat_clean = latest_tag.trim().trim_start_matches('v');
    let cur_ver = Version::parse(cur_clean)
        .map_err(|e| S3FastError::Update(format!("Invalid current version '{current}': {e}")))?;
    let lat_ver = Version::parse(lat_clean)
        .map_err(|e| S3FastError::Update(format!("Invalid release version '{latest_tag}': {e}")))?;
    Ok((lat_ver > cur_ver, lat_ver.to_string()))
}

pub fn parse_sha256_for_asset(checksums_text: &str, asset_name: &str) -> Option<String> {
    for line in checksums_text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        let file_base = file.rsplit(['/', '\\']).next().unwrap_or(file);
        if file_base.eq_ignore_ascii_case(asset_name) && hash.len() == 64 {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn build_http_client(current_version: &str) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("s3fast/{current_version}"))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| S3FastError::Update(format!("Failed to build HTTP client: {e}")))
}

/// Checks GitHub Releases for a newer version of `s3fast`.
pub async fn check_for_updates(current_version: &str) -> Result<UpdateCheckResult> {
    let slug = configured_repo_slug().ok_or_else(|| {
        S3FastError::Update("Update repository URL is not configured.".to_string())
    })?;
    let api_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let client = build_http_client(current_version)?;

    let resp = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| S3FastError::Update(format!("Network error checking for updates: {e}")))?;

    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(S3FastError::Update(format!(
            "No published releases found on github.com/{slug} yet."
        )));
    }
    if !status.is_success() {
        return Err(S3FastError::Update(format!(
            "GitHub API returned HTTP {}",
            status.as_u16()
        )));
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .map_err(|e| S3FastError::Update(format!("Failed to parse GitHub release JSON: {e}")))?;

    let (newer, latest_version) = is_newer_version(current_version, &release.tag_name)?;
    if !newer {
        return Ok(UpdateCheckResult::UpToDate {
            current_version: current_version.trim_start_matches('v').to_string(),
            latest_version,
        });
    }

    let target_asset = expected_asset_name();
    let matched = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(target_asset))
        .or_else(|| {
            if cfg!(target_os = "windows") {
                release
                    .assets
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("s3fast.exe"))
            } else {
                None
            }
        });

    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateCheckResult::Available(UpdateInfo {
        current_version: current_version.trim_start_matches('v').to_string(),
        latest_version,
        tag_name: release.tag_name,
        release_url: release.html_url,
        release_notes: release.body.unwrap_or_default().trim().to_string(),
        published_at: release.published_at,
        asset_name: matched.map(|a| a.name.clone()),
        asset_download_url: matched.map(|a| a.browser_download_url.clone()),
        asset_size: matched.map(|a| a.size),
        checksums_url,
    }))
}

/// Downloads the platform release archive, verifies SHA-256 (when `SHA256SUMS.txt` is published),
/// extracts the executable into `%APPDATA%/s3fast/updates/<tag>/`, and returns its path.
pub async fn download_and_verify_update<F>(info: &UpdateInfo, on_progress: F) -> Result<PathBuf>
where
    F: Fn(u64, Option<u64>) + Send + 'static,
{
    let download_url = info.asset_download_url.as_deref().ok_or_else(|| {
        S3FastError::Update(format!(
            "No binary asset found for this platform ({}).",
            expected_asset_name()
        ))
    })?;
    let asset_name = info.asset_name.as_deref().unwrap_or(expected_asset_name());

    let staging_dir = AppConfig::app_data_dir()?
        .join("updates")
        .join(&info.tag_name);
    std::fs::create_dir_all(&staging_dir)?;

    let archive_path = staging_dir.join(asset_name);
    let client = build_http_client(&info.current_version)?;

    let mut resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| S3FastError::Update(format!("Failed to download update: {e}")))?;

    if !resp.status().is_success() {
        return Err(S3FastError::Update(format!(
            "Download failed with HTTP {}",
            resp.status().as_u16()
        )));
    }

    let total = resp.content_length().or(info.asset_size);
    let mut file = File::create(&archive_path)?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| S3FastError::Update(format!("Download interrupted: {e}")))?
    {
        file.write_all(&chunk)?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        on_progress(downloaded, total);
    }
    file.flush()?;
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());

    if let Some(sums_url) = &info.checksums_url {
        let sums_resp = client
            .get(sums_url)
            .send()
            .await
            .map_err(|e| S3FastError::Update(format!("Failed to fetch SHA256SUMS.txt: {e}")))?;
        if sums_resp.status().is_success() {
            let sums_text = sums_resp
                .text()
                .await
                .map_err(|e| S3FastError::Update(format!("Failed to read SHA256SUMS.txt: {e}")))?;
            if let Some(expected_sha) = parse_sha256_for_asset(&sums_text, asset_name)
                && expected_sha != actual_sha
            {
                let _ = std::fs::remove_file(&archive_path);
                return Err(S3FastError::Update(format!(
                    "SHA-256 verification failed for {asset_name} (expected {expected_sha}, got {actual_sha})."
                )));
            }
        }
    }

    let staged_binary = extract_binary(&archive_path, &staging_dir)?;
    let _ = std::fs::remove_file(&archive_path);
    Ok(staged_binary)
}

#[cfg(target_os = "windows")]
fn extract_binary(archive_path: &Path, staging_dir: &Path) -> Result<PathBuf> {
    let dest = staging_dir.join("s3fast.exe");
    if archive_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        if archive_path != dest {
            std::fs::copy(archive_path, &dest)?;
        }
        return Ok(dest);
    }

    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| S3FastError::Update(format!("Failed to open release zip: {e}")))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| S3FastError::Update(format!("Failed to read zip entry: {e}")))?;
        let entry_name = entry
            .name()
            .map_err(|e| S3FastError::Update(format!("Invalid zip entry name: {e}")))?;
        let name = entry_name.rsplit(['/', '\\']).next().unwrap_or("");
        if name.eq_ignore_ascii_case("s3fast.exe") {
            let mut out = File::create(&dest)?;
            std::io::copy(&mut entry, &mut out)?;
            out.flush()?;
            return Ok(dest);
        }
    }

    Err(S3FastError::Update(
        "s3fast.exe was not found inside the release archive.".to_string(),
    ))
}

#[cfg(not(target_os = "windows"))]
fn extract_binary(archive_path: &Path, staging_dir: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let dest = staging_dir.join("s3fast");
    let file = File::open(archive_path)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    for entry_res in archive
        .entries()
        .map_err(|e| S3FastError::Update(format!("Failed to read release tarball: {e}")))?
    {
        let mut entry =
            entry_res.map_err(|e| S3FastError::Update(format!("Invalid tar entry: {e}")))?;
        let path = entry
            .path()
            .map_err(|e| S3FastError::Update(format!("Invalid tar entry path: {e}")))?;
        let is_target = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "s3fast");
        if is_target && entry.header().entry_type().is_file() {
            let mut out = File::create(&dest)?;
            std::io::copy(&mut entry, &mut out)?;
            out.flush()?;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))?;
            return Ok(dest);
        }
    }

    Err(S3FastError::Update(
        "s3fast binary was not found inside the release archive.".to_string(),
    ))
}

/// Replaces the currently running executable with `staged_binary` and launches the new process.
/// Callers should flush state, shut down the system tray, and quit right after this succeeds.
pub fn apply_staged_update_and_restart(staged_binary: &Path) -> Result<()> {
    let current_exe = std::env::current_exe()
        .map_err(|e| S3FastError::Update(format!("Cannot locate current executable: {e}")))?;

    #[cfg(target_os = "windows")]
    {
        let backup_exe = current_exe.with_extension("exe.old");
        if backup_exe.exists() {
            let _ = std::fs::remove_file(&backup_exe);
        }
        std::fs::rename(&current_exe, &backup_exe).map_err(|e| {
            S3FastError::Update(format!(
                "Cannot replace executable (check folder permissions): {e}"
            ))
        })?;
        if let Err(err) = std::fs::copy(staged_binary, &current_exe) {
            let _ = std::fs::rename(&backup_exe, &current_exe);
            return Err(S3FastError::Update(format!(
                "Failed to install new executable: {err}"
            )));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp_new = current_exe.with_extension("new");
        std::fs::copy(staged_binary, &tmp_new)?;
        std::fs::set_permissions(&tmp_new, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&tmp_new, &current_exe).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_new);
            S3FastError::Update(format!(
                "Cannot replace executable (check folder permissions): {e}"
            ))
        })?;
    }

    let _ = std::fs::remove_file(staged_binary);

    std::process::Command::new(&current_exe)
        .arg("--updated")
        .spawn()
        .map_err(|e| S3FastError::Update(format!("Updated, but failed to relaunch: {e}")))?;

    Ok(())
}

/// Removes leftover `.old` / `.new` files from a previous self-update.
pub fn cleanup_previous_binary() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    #[cfg(target_os = "windows")]
    {
        let old = current_exe.with_extension("exe.old");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let tmp = current_exe.with_extension("new");
        if tmp.exists() {
            let _ = std::fs::remove_file(tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_repo_slugs() {
        assert_eq!(
            parse_github_repo_slug("https://github.com/acme/s3fast"),
            Some("acme/s3fast".to_string())
        );
        assert_eq!(
            parse_github_repo_slug("https://github.com/acme/s3fast.git/"),
            Some("acme/s3fast".to_string())
        );
        assert_eq!(
            parse_github_repo_slug("git@github.com:acme/s3fast.git"),
            Some("acme/s3fast".to_string())
        );
        assert_eq!(
            parse_github_repo_slug("https://gitlab.com/acme/s3fast"),
            None
        );
        assert_eq!(parse_github_repo_slug("https://github.com/acme"), None);
    }

    #[test]
    fn compares_semver_versions_correctly() {
        assert_eq!(
            is_newer_version("0.1.0", "v0.2.0").unwrap(),
            (true, "0.2.0".into())
        );
        assert_eq!(
            is_newer_version("0.2.0", "v0.2.0").unwrap(),
            (false, "0.2.0".into())
        );
        assert_eq!(
            is_newer_version("0.3.0", "v0.2.9").unwrap(),
            (false, "0.2.9".into())
        );
        assert_eq!(
            is_newer_version("0.1.0", "v0.1.1").unwrap(),
            (true, "0.1.1".into())
        );
    }

    #[test]
    fn parses_sha256sums_lines() {
        let sums = "\
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  s3fast-windows-x86_64.zip
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *dist/s3fast-linux-x86_64.tar.gz
";
        assert_eq!(
            parse_sha256_for_asset(sums, "s3fast-windows-x86_64.zip").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            parse_sha256_for_asset(sums, "s3fast-linux-x86_64.tar.gz").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(parse_sha256_for_asset(sums, "missing.zip"), None);
    }

    #[test]
    fn selects_expected_platform_asset() {
        assert_eq!(
            expected_asset_name_for("windows", "x86_64"),
            "s3fast-windows-x86_64.zip"
        );
        assert_eq!(
            expected_asset_name_for("linux", "x86_64"),
            "s3fast-linux-x86_64.tar.gz"
        );
        assert_eq!(
            expected_asset_name_for("macos", "aarch64"),
            "s3fast-macos-arm64.tar.gz"
        );
    }
}
