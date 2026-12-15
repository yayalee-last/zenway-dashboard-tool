//! Only the three files owned by the portable package can be replaced.
use super::release::Identity;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use zip::ZipArchive;

const DESKTOP: &str = "ZentaoWidget.exe";
const MCP: &str = "zentao-mcp.exe";
const MARKER: &str = "rust-package.json";
const MAX_EXE: u64 = 128 * 1024 * 1024;
const MAX_MARKER: u64 = 16 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Package {
    #[serde(flatten)]
    identity: Identity,
    desktop_sha256: String,
    mcp_sha256: String,
}

fn regular_file(path: &Path, limit: u64) -> Result<File, String> {
    let meta = path
        .symlink_metadata()
        .map_err(|_| "绿色版文件缺失，请完整解压后再更新")?;
    if !meta.is_file() || meta.len() > limit {
        return Err("绿色版文件类型或大小异常".into());
    }
    File::open(path).map_err(|_| "无法读取绿色版文件".into())
}

fn verify_binary(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = regular_file(path, MAX_EXE)?;
    let mut dos = [0; 64];
    let mut pe = [0; 26];
    if file.read_exact(&mut dos).is_err()
        || !dos.starts_with(b"MZ")
        || file
            .seek(SeekFrom::Start(
                u32::from_le_bytes(dos[60..].try_into().unwrap()) as u64,
            ))
            .is_err()
        || file.read_exact(&mut pe).is_err()
        || !pe.starts_with(b"PE\0\0\x64\x86")
        || pe[24..] != [0x0b, 0x02]
    {
        return Err("绿色版程序需要 Windows x64 格式".into());
    }
    let mut hash = Sha256::new();
    file.rewind()
        .and_then(|_| io::copy(&mut file, &mut hash))
        .map_err(|_| "读取程序失败")?;
    if format!("{:x}", hash.finalize()) != expected {
        return Err("绿色版程序 SHA-256 不匹配".into());
    }
    Ok(())
}

fn verify(dir: &Path, version: &str) -> Result<String, String> {
    let mut bytes = Vec::new();
    regular_file(&dir.join(MARKER), MAX_MARKER)?
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取绿色版标识")?;
    let package: Package = serde_json::from_slice(&bytes).map_err(|_| "绿色版标识无效")?;
    package.identity.validate(version)?;
    verify_binary(&dir.join(DESKTOP), &package.desktop_sha256)?;
    verify_binary(&dir.join(MCP), &package.mcp_sha256)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(super) fn installed_dir() -> Result<PathBuf, String> {
    if !cfg!(all(target_os = "windows", target_arch = "x86_64")) || cfg!(debug_assertions) {
        return Err("仅 Windows x64 Rust 正式构建支持自更新".into());
    }
    let exe = std::env::current_exe().map_err(|_| "无法确定程序目录")?;
    if exe.file_name() != Some(DESKTOP.as_ref()) {
        return Err("只能更新完整解压的 Rust 绿色版".into());
    }
    let dir = exe.parent().ok_or("无法确定程序目录")?;
    verify(dir, super::CURRENT)?;
    Ok(dir.to_owned())
}

fn extract(bytes: Vec<u8>, dir: &Path, version: &str) -> Result<(TempDir, String), String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "无法读取更新包")?;
    if zip.len() != 3 || zip.has_duplicate_names() || zip.has_overlapping_entries().unwrap_or(true)
    {
        return Err("更新包结构异常".into());
    }
    let stage = tempfile::Builder::new()
        .prefix(".zentao-update-")
        .tempdir_in(dir)
        .map_err(|_| "无法在程序目录暂存更新，请检查写入权限")?;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|_| "无法解压更新包")?;
        // Never let an archive entry supply a filesystem path.
        let (name, limit) = match entry.name_raw() {
            b"ZentaoWidget/ZentaoWidget.exe" => (DESKTOP, MAX_EXE),
            b"ZentaoWidget/zentao-mcp.exe" => (MCP, MAX_EXE),
            b"ZentaoWidget/rust-package.json" => (MARKER, MAX_MARKER),
            _ => return Err("更新包含有未授权的文件名".into()),
        };
        let size = entry.size();
        if !entry.is_file() || !(1..=limit).contains(&size) {
            return Err("更新文件类型或大小异常".into());
        }
        let mut file = File::create_new(stage.path().join(name)).map_err(|_| "无法暂存更新文件")?;
        let written = io::copy(&mut entry.take(size + 1), &mut file).map_err(|_| "解压更新失败")?;
        if written != size {
            return Err("解压长度不匹配".into());
        }
    }
    let hash = verify(stage.path(), version)?;
    Ok((stage, hash))
}

#[cfg(windows)]
fn launch(stage: TempDir, hash: String, log: &Path) -> Result<(), String> {
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    let script = stage.path().join("apply.ps1");
    fs::write(&script, include_str!("apply.ps1")).map_err(|_| "无法写入更新助手")?;
    let system = std::env::var_os("SystemRoot").ok_or("无法定位 Windows 目录")?;
    let powershell = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .env("ZT_PARENT_PID", std::process::id().to_string())
        .env("ZT_MARKER_HASH", hash)
        .env("ZT_UPDATE_LOG", log)
        .current_dir(stage.path().parent().unwrap())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000 | 0x00000200) // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        .spawn()
        .map_err(|_| "无法启动 Windows PowerShell 更新助手")?;
    let ready = stage.path().join("ready");
    let deadline = Instant::now() + Duration::from_secs(10);
    while matches!(child.try_wait(), Ok(None)) {
        if ready.is_file() {
            // The helper is waiting on our PID and now owns its unique staging directory.
            let _ = stage.keep();
            return Ok(());
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("更新助手未就绪，请检查程序目录权限及更新日志".into())
}

pub(super) fn prepare(dir: &Path, bytes: Vec<u8>, version: &str, log: &Path) -> Result<(), String> {
    let (stage, hash) = extract(bytes, dir, version)?;
    #[cfg(windows)]
    return launch(stage, hash, log);
    #[cfg(not(windows))]
    {
        let _ = (stage, hash, log);
        Err("仅 Windows 支持自更新".into())
    }
}
