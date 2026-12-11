use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;
use std::path::Path;
use url::Url;

/// Current compiled crate version from `Cargo.toml`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default GitHub `owner/repo` slug queried for DrieIce releases.
pub const DEFAULT_UPDATE_REPO: &str = "hsiang086/DrieIce";

/// Semantic version parsed from a Cargo version or GitHub release tag.
///
/// Pre-release versions (`is_prerelease == true`) order strictly less than the
/// final release of the same `major.minor.patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub is_prerelease: bool,
}

impl SemVer {
    /// Parses `M.m.p`, optional leading `v`/`V`, optional `-prerelease`, and optional `+build`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        // Strip optional `+build` metadata.
        let before_build = match without_v.split_once('+') {
            Some((core, build)) if !build.is_empty() => core,
            Some(_) => return None,
            None => without_v,
        };

        // Split optional `-prerelease` tag.
        let (core, is_prerelease) = match before_build.split_once('-') {
            Some((c, pre)) if !pre.is_empty() => (c, true),
            Some(_) => return None,
            None => (before_build, false),
        };

        let mut parts = core.split('.');
        let major = parse_u64_strict(parts.next()?)?;
        let minor = parse_u64_strict(parts.next()?)?;
        let patch = parse_u64_strict(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }

        Some(Self {
            major,
            minor,
            patch,
            is_prerelease,
        })
    }
}

fn parse_u64_strict(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch, !self.is_prerelease).cmp(&(
            other.major,
            other.minor,
            other.patch,
            !other.is_prerelease,
        ))
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Verified metadata for a newer GitHub Release ready for download & verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub html_url: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub checksum_url: Option<String>,
}

/// Outcome of comparing the latest GitHub Release against `current_version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate { current: String, latest: String },
    Available(ReleaseInfo),
}

/// Validates a GitHub `owner/name` repository slug (`[A-Za-z0-9._-]+/[A-Za-z0-9._-]+`).
pub fn is_valid_update_repo(repo: &str) -> bool {
    let trimmed = repo.trim();
    let Some((owner, name)) = trimmed.split_once('/') else {
        return false;
    };
    if name.contains('/') {
        return false;
    }
    is_valid_repo_segment(owner) && is_valid_repo_segment(name)
}

fn is_valid_repo_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Strictly validates that a release/asset/checksum URL uses HTTPS on an official GitHub host.
pub fn is_allowed_download_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    ) {
        return true;
    }
    if let Some(prefix) = lower.strip_suffix(".githubusercontent.com") {
        return !prefix.is_empty()
            && !prefix.starts_with('.')
            && !prefix.ends_with('.')
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    }
    false
}

#[derive(Deserialize)]
struct GitHubReleasePayload {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAssetPayload>,
}

#[derive(Deserialize)]
struct GitHubAssetPayload {
    name: String,
    browser_download_url: String,
}

/// Parses a GitHub Releases API JSON payload and determines whether a newer macOS release exists.
pub fn parse_github_release(
    json: &str,
    current_version: &str,
    target_arch: &str,
) -> Result<UpdateCheckOutcome, String> {
    let payload: GitHubReleasePayload =
        serde_json::from_str(json).map_err(|e| format!("invalid GitHub release JSON: {e}"))?;

    if payload.draft {
        return Err("latest release is marked as draft".to_string());
    }
    if payload.prerelease {
        return Err("latest release is marked as prerelease".to_string());
    }

    let current = SemVer::parse(current_version)
        .ok_or_else(|| format!("invalid current version: {current_version}"))?;
    let latest = SemVer::parse(&payload.tag_name)
        .ok_or_else(|| format!("invalid release tag version: {}", payload.tag_name))?;

    let current_clean = strip_leading_v(current_version).to_string();
    let latest_clean = strip_leading_v(&payload.tag_name).to_string();

    if latest <= current {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: current_clean,
            latest: latest_clean,
        });
    }

    let asset = select_macos_asset(&payload.assets, target_arch)
        .ok_or_else(|| format!("no macOS release archive found for arch `{target_arch}`"))?;

    if !is_allowed_download_url(&asset.browser_download_url) {
        return Err(format!(
            "untrusted release asset URL: {}",
            asset.browser_download_url
        ));
    }

    let checksum_url = match payload.assets.iter().find(|a| {
        a.name.eq_ignore_ascii_case("SHA256SUMS.txt")
            || a.name.eq_ignore_ascii_case("SHA256SUMS")
    }) {
        Some(sum_asset) => {
            if !is_allowed_download_url(&sum_asset.browser_download_url) {
                return Err(format!(
                    "untrusted checksum URL: {}",
                    sum_asset.browser_download_url
                ));
            }
            Some(sum_asset.browser_download_url.clone())
        }
        None => None,
    };

    let html_url = if payload.html_url.trim().is_empty() {
        String::new()
    } else if is_allowed_download_url(&payload.html_url) {
        payload.html_url.trim().to_string()
    } else {
        return Err(format!("untrusted release page URL: {}", payload.html_url));
    };

    Ok(UpdateCheckOutcome::Available(ReleaseInfo {
        version: latest_clean,
        tag: payload.tag_name.trim().to_string(),
        html_url,
        notes: payload.body.unwrap_or_default().trim().to_string(),
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        checksum_url,
    }))
}

fn strip_leading_v(s: &str) -> &str {
    let trimmed = s.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

fn select_macos_asset<'a>(
    assets: &'a [GitHubAssetPayload],
    target_arch: &str,
) -> Option<&'a GitHubAssetPayload> {
    let zips: Vec<&GitHubAssetPayload> = assets
        .iter()
        .filter(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
        .collect();
    if zips.is_empty() {
        return None;
    }

    let arch = target_arch.trim().to_ascii_lowercase();
    let is_x86 = matches!(arch.as_str(), "x86_64" | "amd64" | "intel");
    let is_arm = matches!(arch.as_str(), "aarch64" | "arm64");

    // 1. Exact target-architecture match.
    if is_x86 {
        if let Some(a) = zips.iter().copied().find(|a| {
            let n = a.name.to_ascii_lowercase();
            (n.contains("x86_64") || n.contains("intel"))
                && !n.contains("arm64")
                && !n.contains("aarch64")
        }) {
            return Some(a);
        }
    } else if is_arm {
        if let Some(a) = zips.iter().copied().find(|a| {
            let n = a.name.to_ascii_lowercase();
            (n.contains("arm64") || n.contains("aarch64"))
                && !n.contains("x86_64")
                && !n.contains("intel")
        }) {
            return Some(a);
        }
    }

    // 2. Universal macOS archive fallback.
    if let Some(a) = zips
        .iter()
        .copied()
        .find(|a| a.name.to_ascii_lowercase().contains("universal"))
    {
        return Some(a);
    }

    // 3. Generic macOS archive fallback (excluding the opposite architecture).
    zips.into_iter().find(|a| {
        let n = a.name.to_ascii_lowercase();
        let mentions_mac = n.contains("macos") || n.contains("darwin");
        let wrong_arch = (is_x86 && (n.contains("arm64") || n.contains("aarch64")))
            || (is_arm && (n.contains("x86_64") || n.contains("intel")));
        mentions_mac && !wrong_arch
    })
}

/// Parses `shasum -a 256` output and returns the lowercase 64-hex digest matching `expected_filename`.
pub fn parse_sha256_sums(contents: &str, expected_filename: &str) -> Option<String> {
    let expected_base = Path::new(expected_filename).file_name()?.to_str()?;
    let stripped = contents.strip_prefix('\u{feff}').unwrap_or(contents);

    for raw_line in stripped.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (hash, rest) = line.split_once(char::is_whitespace)?;
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let file_token = rest.trim_start();
        let file_token = file_token.strip_prefix('*').unwrap_or(file_token).trim();
        if file_token.is_empty() {
            continue;
        }
        let basename = Path::new(file_token).file_name().and_then(|n| n.to_str());
        if basename == Some(expected_base) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RELEASE_JSON: &str = r###"{
        "tag_name": "v0.2.0",
        "draft": false,
        "prerelease": false,
        "html_url": "https://github.com/hsiang086/DrieIce/releases/tag/v0.2.0",
        "body": "## Highlights\n- Native self-updater",
        "assets": [
            {
                "name": "DrieIce-v0.2.0-macos-x86_64.zip",
                "browser_download_url": "https://github.com/hsiang086/DrieIce/releases/download/v0.2.0/DrieIce-v0.2.0-macos-x86_64.zip"
            },
            {
                "name": "DrieIce-v0.2.0-macos-arm64.zip",
                "browser_download_url": "https://github.com/hsiang086/DrieIce/releases/download/v0.2.0/DrieIce-v0.2.0-macos-arm64.zip"
            },
            {
                "name": "SHA256SUMS.txt",
                "browser_download_url": "https://github.com/hsiang086/DrieIce/releases/download/v0.2.0/SHA256SUMS.txt"
            }
        ]
    }"###;

    #[test]
    fn semver_parsing_and_ordering_with_prerelease() {
        let v010_alpha = SemVer::parse("v0.1.0-alpha.1").unwrap();
        let v010 = SemVer::parse("0.1.0").unwrap();
        let v010_upper = SemVer::parse("V0.1.0+build.42").unwrap();
        let v020_rc = SemVer::parse("v0.2.0-rc1").unwrap();
        let v020 = SemVer::parse("v0.2.0").unwrap();
        let v100 = SemVer::parse("1.0.0").unwrap();

        assert_eq!(v010, v010_upper);
        assert!(v010_alpha < v010);
        assert!(v010 < v020_rc);
        assert!(v020_rc < v020);
        assert!(v020 < v100);
        assert_eq!(v020.to_string(), "0.2.0");

        assert!(SemVer::parse("").is_none());
        assert!(SemVer::parse("v1.2").is_none());
        assert!(SemVer::parse("1.2.3.4").is_none());
        assert!(SemVer::parse("1.2.3-").is_none());
        assert!(SemVer::parse("1.2.3+").is_none());
        assert!(SemVer::parse("abc").is_none());
    }

    #[test]
    fn allowed_download_url_enforces_https_and_github_hosts() {
        assert!(is_allowed_download_url(
            "https://github.com/hsiang086/DrieIce/releases/download/v0.1.0/DrieIce.zip"
        ));
        assert!(is_allowed_download_url(
            "https://api.github.com/repos/hsiang086/DrieIce/releases/latest"
        ));
        assert!(is_allowed_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(is_allowed_download_url(
            "https://release-assets.githubusercontent.com/file.zip"
        ));
        assert!(is_allowed_download_url(
            "https://codeload.githubusercontent.com/foo"
        ));

        // Reject HTTP, untrusted hosts, suffix tricks, and embedded credentials.
        assert!(!is_allowed_download_url(
            "http://github.com/hsiang086/DrieIce/releases/download/v0.1.0/DrieIce.zip"
        ));
        assert!(!is_allowed_download_url("https://evil.com/DrieIce.zip"));
        assert!(!is_allowed_download_url(
            "https://github.com.evil.com/DrieIce.zip"
        ));
        assert!(!is_allowed_download_url(
            "https://evilgithubusercontent.com/DrieIce.zip"
        ));
        assert!(!is_allowed_download_url(
            "https://user:pass@github.com/hsiang086/DrieIce"
        ));
        assert!(!is_allowed_download_url("file:///tmp/DrieIce.zip"));
    }

    #[test]
    fn validates_github_repo_slugs() {
        assert!(is_valid_update_repo("hsiang086/DrieIce"));
        assert!(is_valid_update_repo("org-1/repo.name_2"));
        assert!(!is_valid_update_repo(""));
        assert!(!is_valid_update_repo("hsiang086"));
        assert!(!is_valid_update_repo("a/b/c"));
        assert!(!is_valid_update_repo("../evil"));
        assert!(!is_valid_update_repo("owner/repo;rm -rf /"));
    }

    #[test]
    fn parses_github_release_and_selects_arch_assets() {
        // Newer release selects x86_64 asset.
        let x86 = parse_github_release(SAMPLE_RELEASE_JSON, "0.1.0", "x86_64").unwrap();
        match x86 {
            UpdateCheckOutcome::Available(info) => {
                assert_eq!(info.version, "0.2.0");
                assert_eq!(info.tag, "v0.2.0");
                assert_eq!(info.asset_name, "DrieIce-v0.2.0-macos-x86_64.zip");
                assert!(info.checksum_url.is_some());
            }
            other => panic!("expected Available, got {other:?}"),
        }

        // Newer release selects arm64 asset on aarch64.
        let arm = parse_github_release(SAMPLE_RELEASE_JSON, "0.1.0", "aarch64").unwrap();
        match arm {
            UpdateCheckOutcome::Available(info) => {
                assert_eq!(info.asset_name, "DrieIce-v0.2.0-macos-arm64.zip");
            }
            other => panic!("expected Available, got {other:?}"),
        }

        // Same or newer current version -> UpToDate.
        assert_eq!(
            parse_github_release(SAMPLE_RELEASE_JSON, "0.2.0", "x86_64").unwrap(),
            UpdateCheckOutcome::UpToDate {
                current: "0.2.0".to_string(),
                latest: "0.2.0".to_string(),
            }
        );
        assert_eq!(
            parse_github_release(SAMPLE_RELEASE_JSON, "0.3.0", "x86_64").unwrap(),
            UpdateCheckOutcome::UpToDate {
                current: "0.3.0".to_string(),
                latest: "0.2.0".to_string(),
            }
        );

        // Reject untrusted asset URL.
        let evil_json = SAMPLE_RELEASE_JSON.replace(
            "https://github.com/hsiang086/DrieIce/releases/download/v0.2.0/DrieIce-v0.2.0-macos-x86_64.zip",
            "https://evil.example/DrieIce-v0.2.0-macos-x86_64.zip",
        );
        assert!(parse_github_release(&evil_json, "0.1.0", "x86_64").is_err());

        // Reject draft and prerelease.
        let draft_json = SAMPLE_RELEASE_JSON.replace("\"draft\": false", "\"draft\": true");
        assert!(parse_github_release(&draft_json, "0.1.0", "x86_64").is_err());
        let pre_json = SAMPLE_RELEASE_JSON.replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(parse_github_release(&pre_json, "0.1.0", "x86_64").is_err());
    }

    #[test]
    fn parses_sha256_sums_strictly() {
        let valid_hash = "A1B2C3D4E5F60718293A4B5C6D7E8F90123456789ABCDEF0123456789ABCDEF0";
        let other_hash = "0000000000000000000000000000000000000000000000000000000000000001";
        let contents = format!(
            "\u{feff}# checksums\n\
            {other_hash}  DrieIce-v0.2.0-macos-arm64.zip\n\
            {valid_hash}  DrieIce-v0.2.0-macos-x86_64.zip\n\
            short_hash  broken.zip\n\
            zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz  nonhex.zip\n"
        );

        assert_eq!(
            parse_sha256_sums(&contents, "DrieIce-v0.2.0-macos-x86_64.zip"),
            Some(valid_hash.to_ascii_lowercase())
        );

        // Supports binary-mode `*filename` and `./filename`.
        let binary_fmt = format!("{valid_hash} *./DrieIce-v0.2.0-macos-x86_64.zip\n");
        assert_eq!(
            parse_sha256_sums(&binary_fmt, "DrieIce-v0.2.0-macos-x86_64.zip"),
            Some(valid_hash.to_ascii_lowercase())
        );

        // Rejects short, non-hex, and missing entries.
        assert_eq!(parse_sha256_sums(&contents, "broken.zip"), None);
        assert_eq!(parse_sha256_sums(&contents, "nonhex.zip"), None);
        assert_eq!(parse_sha256_sums(&contents, "missing.zip"), None);
    }
}
