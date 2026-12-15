//! Only the official release API decides which bytes may be installed. The public
//! mirror can transport an asset only after GitHub has supplied its SHA-256.
use reqwest::{Client, Url, redirect::Policy};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;

const API: &str = "https://api.github.com/repos/yayalee-last/zenway-dashboard-tool/releases/latest";
const DOWNLOAD: &str = "https://github.com/yayalee-last/zenway-dashboard-tool/releases/download";
const MANIFEST: &str = "ZentaoWidget-rust-update.json";
const ZIP: &str = "ZentaoWidget-rust-win32-x64.zip";
const JSON_TIMEOUT: Duration = Duration::from_secs(12);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Identity {
    schema_version: u32,
    product: String,
    runtime: String,
    version: String,
    platform: String,
    arch: String,
}

impl Identity {
    pub(super) fn validate(&self, version: &str) -> Result<(), String> {
        if self.schema_version != 1
            || self.product != "zentao-widget"
            || self.runtime != "tauri"
            || self.version != version
            || self.platform != "win32"
            || self.arch != "x64"
        {
            return Err("Rust 更新包的应用、版本、平台或架构不匹配".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
pub(super) struct Asset {
    name: String,
    state: String,
    browser_download_url: String,
    size: usize,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(flatten)]
    identity: Identity,
    asset: String,
    size: usize,
    sha256: String,
}

#[derive(Clone)]
pub(super) struct Update {
    pub version: String,
    pub notes: String,
    archive: Asset,
}

impl Release {
    fn asset(&self, name: &str, limit: usize) -> Result<Asset, String> {
        let mut matches = self.assets.iter().filter(|a| a.name == name);
        let asset = matches.next().ok_or("最新发行版缺少 Rust 更新文件")?;
        let digest = asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"));
        if matches.next().is_some()
            || asset.state != "uploaded"
            || asset.browser_download_url != format!("{DOWNLOAD}/{}/{name}", self.tag_name)
            || !(1..=limit).contains(&asset.size)
            || !digest.is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(format!("GitHub 上的 {name} 地址、大小或摘要无效"));
        }
        Ok(asset.clone())
    }

    fn select(self) -> Result<Option<(Update, Asset)>, String> {
        let tag = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        let version = Version::parse(tag).map_err(|_| "发行版标签无效")?;
        if self.draft
            || self.prerelease
            || !version.pre.is_empty()
            || !version.build.is_empty()
            || version <= Version::parse(super::CURRENT).unwrap()
        {
            return Ok(None);
        }
        // Never select a generic ZIP or an Electron package, even as a fallback.
        let archive = self.asset(ZIP, 64 * 1024 * 1024)?;
        let manifest = self.asset(MANIFEST, 16 * 1024)?;
        let notes = self.body.unwrap_or_default().chars().take(4000).collect();
        Ok(Some((
            Update {
                version: version.to_string(),
                notes,
                archive,
            },
            manifest,
        )))
    }
}

impl Update {
    fn validate(&self, bytes: &[u8]) -> Result<(), String> {
        let manifest: Manifest = serde_json::from_slice(bytes).map_err(|_| "Rust 更新清单无效")?;
        manifest.identity.validate(&self.version)?;
        if manifest.asset != ZIP
            || manifest.size != self.archive.size
            || !self.archive.matches_hash(&manifest.sha256)
        {
            return Err("Rust 更新清单与 GitHub 发行附件不匹配".into());
        }
        Ok(())
    }

    pub async fn download(&self, progress: impl Fn(u8)) -> Result<Vec<u8>, String> {
        self.archive.fetch(&client()?, progress).await
    }
}

fn trusted_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

fn client() -> Result<Client, String> {
    Client::builder()
        .user_agent("zentao-widget-rust-updater")
        .https_only(true)
        .referer(false)
        .connect_timeout(IDLE_TIMEOUT)
        .read_timeout(IDLE_TIMEOUT)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() <= 3 && trusted_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|_| "无法初始化更新服务".into())
}

fn network_error(error: reqwest::Error) -> String {
    // Signed redirect URLs must not appear in events or logs.
    if error.is_timeout() {
        "更新请求超时"
    } else {
        "连接更新服务失败"
    }
    .into()
}

async fn read_response(
    request: reqwest::RequestBuilder,
    limit: usize,
    progress: impl Fn(u8),
) -> Result<Vec<u8>, String> {
    let mut response = request.send().await.map_err(network_error)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("更新请求失败，HTTP {}", response.status().as_u16()));
    }
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err("更新响应过大".into());
    }
    let mut data = Vec::with_capacity(limit);
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if chunk.len() > limit - data.len() {
            return Err("更新响应过大".into());
        }
        data.extend_from_slice(&chunk);
        progress((data.len() * 100 / limit) as u8);
    }
    Ok(data)
}

impl Asset {
    fn matches_hash(&self, hash: &str) -> bool {
        self.digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .is_some_and(|expected| expected.eq_ignore_ascii_case(hash))
    }

    async fn fetch(&self, client: &Client, progress: impl Fn(u8)) -> Result<Vec<u8>, String> {
        let url = &self.browser_download_url;
        let mirror = format!("https://gh-proxy.com/{url}");
        let mut error = String::new();
        for route in [url, &mirror] {
            progress(0);
            let mut request = client.get(route);
            if self.name == MANIFEST {
                request = request.timeout(JSON_TIMEOUT);
            }
            error = match read_response(request, self.size, &progress).await {
                Ok(bytes)
                    if bytes.len() == self.size
                        && self.matches_hash(&format!("{:x}", Sha256::digest(&bytes))) =>
                {
                    return Ok(bytes);
                }
                Ok(_) => "更新文件长度或 SHA-256 校验失败".into(),
                Err(e) => e,
            };
        }
        Err(error)
    }
}

pub(super) async fn check() -> Result<Option<Update>, String> {
    let client = client()?;
    let bytes = read_response(client.get(API).timeout(JSON_TIMEOUT), 1024 * 1024, |_| {}).await?;
    let release: Release = serde_json::from_slice(&bytes).map_err(|_| "GitHub 发行版数据无效")?;
    let Some((update, manifest)) = release.select()? else {
        return Ok(None);
    };
    update.validate(&manifest.fetch(&client, |_| {}).await?)?;
    Ok(Some(update))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release() -> Release {
        let assets = [ZIP, MANIFEST].map(|name| Asset {
            name: name.into(),
            state: "uploaded".into(),
            browser_download_url: format!("{DOWNLOAD}/v99.0.0/{name}"),
            size: 123,
            digest: Some(format!("sha256:{}", "a".repeat(64))),
        });
        Release {
            tag_name: "v99.0.0".into(),
            draft: false,
            prerelease: false,
            body: None,
            assets: assets.into(),
        }
    }

    #[test]
    fn rejects_electron_assets_missing_digests_and_foreign_hosts() {
        let mut legacy = release();
        legacy.assets[0].name = "ZentaoWidget-win32-x64.zip".into();
        assert!(legacy.select().is_err());
        let mut unsigned = release();
        unsigned.assets[1].digest = None;
        assert!(unsigned.select().is_err());
        let mut foreign = release();
        foreign.assets[0].browser_download_url = "https://example.org/file.zip".into();
        assert!(foreign.select().is_err());
        let mut current = release();
        current.tag_name = super::super::CURRENT.into();
        assert!(current.select().unwrap().is_none());
    }

    #[test]
    fn manifest_must_match_github_and_the_rust_runtime() {
        let (update, _) = release().select().unwrap().unwrap();
        let manifest = json!({
            "schemaVersion": 1, "product": "zentao-widget", "runtime": "tauri",
            "version": "99.0.0", "platform": "win32", "arch": "x64",
            "asset": ZIP, "size": 123, "sha256": "a".repeat(64)
        });
        assert!(update.validate(manifest.to_string().as_bytes()).is_ok());
        for (key, wrong) in [
            ("runtime", json!("electron")),
            ("version", json!("0.0.1")),
            ("arch", json!("arm64")),
            ("size", json!(124)),
            ("sha256", json!("b".repeat(64))),
        ] {
            let mut invalid = manifest.clone();
            invalid[key] = wrong;
            assert!(update.validate(invalid.to_string().as_bytes()).is_err());
        }
    }
}
