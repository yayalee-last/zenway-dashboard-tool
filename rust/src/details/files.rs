use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use reqwest::{Response, StatusCode, header::CONTENT_DISPOSITION};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::fs;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

use super::{Kind, Zentao, entries, number, record_id, text, valid_id};

const SAVE_ERROR: &str = "保存附件失败，请检查磁盘空间及目录权限";
const INVALID_CACHE: &str = "附件缓存路径异常，已停止打开";
const UNSAFE: &str = "为安全起见，挂件不直接打开此类附件，请在禅道网页核对";
const SIZE_ERROR: &str = "附件大小与详情不符，请刷新后重试";

// Fixed-size stripes serialize a given version across clients without retaining
// accounts or per-download state after cancellation. Every click rechecks access.
static DOWNLOADS: [Mutex<()>; 64] = [const { Mutex::const_new(()) }; 64];
static DEVICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:con|conin\$|conout\$|prn|aux|nul|clock\$|(?:com|lpt)[0-9¹²³]) *(?:\.|$)")
        .unwrap()
});

fn known_not_deleted(row: &Value) -> bool {
    match row.get("deleted") {
        None | Some(Value::Bool(false)) => true,
        Some(flag) => flag == 0 || flag == "0",
    }
}

fn files(row: &Value) -> impl Iterator<Item = (u64, &Value)> {
    // Only an explicit file ID establishes membership. A numeric collection key
    // could also be an array index, unlike the display-only child task fallback.
    entries(&row["files"]).into_iter().filter_map(|(_, file)| {
        let id = record_id(file)?;
        (known_not_deleted(file) && file["title"].is_string()).then_some((id, file))
    })
}

pub(super) fn list(row: &Value) -> Value {
    Value::Array(
        files(row)
            .map(|(id, file)| json!({"id": id, "name": file["title"]}))
            .collect(),
    )
}

fn allowed_extension(ext: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        "txt", "log", "md", "csv", "tsv", "json", "pdf", "rtf", "doc", "docx", "xls", "xlsx",
        "ppt", "pptx", "odt", "ods", "odp", "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif",
        "tiff", "psd", "mp3", "wav", "ogg", "flac", "m4a", "mp4", "webm", "avi", "mov", "mkv",
        "zip", "rar", "7z", "tar", "gz", "bz2", "xz", "tgz",
    ];
    EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
}

fn filename(file: &Value) -> Result<String, String> {
    let title = text(&file["title"]);
    let declared = text(&file["extension"]).trim_start_matches('.');
    if !declared.is_empty() && !allowed_extension(declared) {
        return Err(UNSAFE.into());
    }
    let name = title.replace(
        |c: char| {
            c.is_control()
                || "<>:\"/\\|?*".contains(c)
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        },
        "_",
    );
    let name = name.trim_matches(['.', ' ']);
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, declared));
    // Check the actual Windows extension, including after stripping trailing dots
    // and spaces. Never use Content-Disposition, URL or server storage paths.
    if !allowed_extension(ext) {
        return Err(UNSAFE.into());
    }
    let mut stem = stem.chars().take(100).collect::<String>();
    stem.truncate(stem.floor_char_boundary(200));
    if stem.is_empty() {
        stem.push_str("附件");
    }
    if DEVICE.is_match(&stem) {
        stem.insert(0, '_');
    }
    Ok(format!("{stem}.{ext}"))
}

async fn metadata(path: &Path) -> Result<Option<std::fs::Metadata>, String> {
    let metadata = match fs::symlink_metadata(path).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(SAVE_ERROR.into()),
    };
    if metadata.is_symlink() {
        return Err(INVALID_CACHE.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions and other reparse points can also redirect a cache path.
        if metadata.file_attributes() & 0x0400 != 0 {
            return Err(INVALID_CACHE.into());
        }
    }
    Ok(Some(metadata))
}

async fn directory(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).await.map_err(|_| SAVE_ERROR)?;
    if !metadata(path).await?.is_some_and(|m| m.is_dir()) {
        return Err(INVALID_CACHE.into());
    }
    Ok(())
}

impl Zentao {
    // Never fetch a URL from rich text or metadata. The shared client has
    // redirect::Policy::none(), and only the configured REST origin gets Token.
    pub(super) async fn file_response(&self, id: u64) -> Result<Response, String> {
        let url = format!("{}/api.php/v1/files/{id}", self.base_url());
        let mut token = self.token(None).await?;
        let mut refreshed = false;
        loop {
            let response = self
                .http
                .get(&url)
                .header("Token", token.clone())
                .send()
                .await
                .map_err(|_| "附件下载失败，连接失败或超时")?;
            match response.status() {
                StatusCode::OK => return Ok(response),
                StatusCode::UNAUTHORIZED if !refreshed => {
                    drop(response);
                    token = self.token(Some(&token)).await?;
                    refreshed = true;
                }
                StatusCode::UNAUTHORIZED => return Err("附件登录失效，请检查账号配置".into()),
                StatusCode::FORBIDDEN => return Err("无权限下载此附件".into()),
                status if status.is_redirection() => return Err("已阻止附件下载重定向".into()),
                status => return Err(format!("附件下载失败（HTTP {}）", status.as_u16())),
            }
        }
    }

    /// Verify membership using fresh detail data, then return a complete cached
    /// copy. Only the desktop host may decide to invoke the system opener.
    pub async fn attachment(
        &self,
        kind: Kind,
        id: u64,
        file_id: u64,
        cache_root: &Path,
    ) -> Result<PathBuf, String> {
        if !valid_id(file_id) {
            return Err("附件编号无效".into());
        }
        let row = self.desktop_record(kind, id).await?;
        self.cache_attachment(kind, id, file_id, cache_root, &row, u64::MAX)
            .await
    }

    pub async fn detail_attachment(
        &self,
        kind: Kind,
        id: u64,
        file_id: u64,
    ) -> Result<PathBuf, String> {
        let row = self.desktop_record(kind, id).await?;
        if self.my_work(kind, &row).is_none() {
            return Err("记录不可用或当前未指派给本账号".into());
        }
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or("缺少有效的本地缓存目录")?
            .join("zentao-widget-mcp-files");
        self.cache_attachment(kind, id, file_id, &root, &row, 64 * 1024 * 1024)
            .await
    }

    async fn cache_attachment(
        &self,
        kind: Kind,
        id: u64,
        file_id: u64,
        cache_root: &Path,
        row: &Value,
        limit: u64,
    ) -> Result<PathBuf, String> {
        let actions = super::history_actions(row, kind);
        let mut matches = files(row)
            .chain(actions.into_iter().flat_map(files))
            .filter(|(n, _)| *n == file_id);
        let (_, file) = matches.next().ok_or("此任务或缺陷已无该附件，请刷新详情")?;
        if !known_not_deleted(row) || matches.next().is_some() {
            return Err("附件归属无法确认，请刷新详情".into());
        }
        let name = filename(file)?;
        let size = match file.get("size") {
            None | Some(Value::Null) => None,
            Some(size) => Some(number(size).ok_or("附件大小无效，请刷新详情")?),
        };
        if size.is_some_and(|n| n > limit) {
            return Err("附件超过后台读取上限 64 MiB".into());
        }
        let key = serde_json::to_vec(&(
            self.base_url(),
            self.account().to_lowercase(),
            kind,
            id,
            file_id,
            &file["title"],
            &file["extension"],
            size,
            &file["pathname"],
            &file["addedDate"],
        ))
        .map_err(|_| "附件信息无效")?;
        let digest = Sha256::digest(key);
        let _lock = DOWNLOADS[usize::from(digest[0]) % DOWNLOADS.len()]
            .lock()
            .await;
        let folder = cache_root.join(format!("{digest:x}"));
        let path = folder.join(name);
        directory(cache_root).await?;
        directory(&folder).await?;
        if let Some(cached) = metadata(&path).await? {
            if !cached.is_file() {
                return Err(INVALID_CACHE.into());
            }
            if cached.len() <= limit && size.is_none_or(|n| n == cached.len()) {
                return Ok(path);
            }
        }
        let response = self.file_response(file_id).await?;
        save(response, size, limit, &folder, &path).await?;
        Ok(path)
    }
}

async fn save(
    mut response: Response,
    size: Option<u64>,
    limit: u64,
    folder: &Path,
    path: &Path,
) -> Result<(), String> {
    let attachment = response
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.as_bytes().split(|&byte| byte == b';').next())
        .is_some_and(|v| v.trim_ascii().eq_ignore_ascii_case(b"attachment"));
    if !attachment {
        return Err("附件接口未返回文件，请检查登录状态及下载权限".into());
    }
    if let (Some(expected), Some(length)) = (size, response.content_length())
        && expected != length
    {
        return Err(SIZE_ERROR.into());
    }
    // The TempPath guard removes partial bytes on every error or cancellation.
    // Publish in a single rename on the same filesystem only after flushing.
    let (file, temp) = tempfile::NamedTempFile::new_in(folder)
        .map_err(|_| SAVE_ERROR)?
        .into_parts();
    let mut output = fs::File::from_std(file);
    let mut written = 0u64;
    let mut magic = Vec::with_capacity(2);
    while let Some(chunk) = response.chunk().await.map_err(|_| "附件下载中断，请重试")? {
        written += chunk.len() as u64;
        if written > limit {
            return Err("附件超过后台读取上限 64 MiB".into());
        }
        if size.is_some_and(|n| written > n) {
            return Err(SIZE_ERROR.into());
        }
        if magic.len() < 2 {
            magic.extend(chunk.iter().take(2 - magic.len()).copied());
            if magic == b"MZ" {
                return Err(UNSAFE.into());
            }
        }
        output.write_all(&chunk).await.map_err(|_| SAVE_ERROR)?;
    }
    if size.is_some_and(|n| n != written) {
        return Err(SIZE_ERROR.into());
    }
    output.flush().await.map_err(|_| SAVE_ERROR)?;
    drop(output);
    temp.persist(path).map_err(|_| SAVE_ERROR)?;
    Ok(())
}
