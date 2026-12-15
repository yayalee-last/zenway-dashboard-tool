use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

use crate::Config;

pub fn default_config_path() -> Result<PathBuf, String> {
    if !cfg!(windows) {
        return Err("请用 ZENTAO_MCP_CONFIG 指定配置文件".into());
    }
    let root = PathBuf::from(std::env::var_os("APPDATA").ok_or("缺少 APPDATA")?);
    if !root.is_absolute() {
        return Err("APPDATA 必须是绝对路径".into());
    }
    Ok(root.join("zentao-widget-rust/config.json"))
}

#[cfg(windows)]
fn protect(input: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let blob = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(|_| "凭据过长")?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI accepts the input as a read-only blob. On success its output belongs
    // to the caller and must be freed with LocalFree after making a copy.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &blob,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err("无法使用当前 Windows 账号保护或读取禅道密码".into());
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>, String> {
    Err("Windows 加密配置仅可由本机用户使用".into())
}

pub fn read_settings(path: &Path) -> Result<Value, String> {
    let raw = fs::read(path).map_err(|_| "无法读取禅道配置，请检查设置或 ZENTAO_MCP_CONFIG")?;
    let mut settings: Value = serde_json::from_slice(&raw).map_err(|_| "禅道配置格式错误")?;
    let object = settings.as_object_mut().ok_or("禅道配置须为 JSON 对象")?;
    if let Some(encoded) = object.remove("protectedPassword") {
        let encrypted = STANDARD
            .decode(encoded.as_str().ok_or("加密密码格式错误")?)
            .map_err(|_| "加密密码格式错误")?;
        let password =
            String::from_utf8(protect(&encrypted, false)?).map_err(|_| "密码编码无效")?;
        object.insert("password".into(), password.into());
    }
    Ok(settings)
}

pub fn load_config(path: &Path) -> Result<Config, String> {
    serde_json::from_value(read_settings(path)?)
        .map_err(|_| "禅道配置格式错误或缺少必要字段".into())
}

pub fn save_settings(path: &Path, settings: &Value) -> Result<(), String> {
    let mut data = settings.as_object().ok_or("配置无效")?.clone();
    let password = data.remove("password").ok_or("缺少密码字段")?;
    let password = password.as_str().ok_or("密码必须是文本")?;
    data.remove("protectedPassword");
    if !password.is_empty() {
        data.insert(
            "protectedPassword".into(),
            STANDARD.encode(protect(password.as_bytes(), true)?).into(),
        );
    }
    let dir = path.parent().ok_or("配置目录无效")?;
    fs::create_dir_all(dir).map_err(|_| "无法创建配置目录")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "无法创建临时配置")?;
    serde_json::to_writer_pretty(&mut tmp, &data).map_err(|_| "写入配置失败")?;
    tmp.flush()
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| "保存配置失败")?;
    tmp.persist(path).map_err(|_| "替换配置失败")?;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn protects_saved_password_and_reads_legacy_settings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.json");
        let original = json!({"account":"fixture", "password":"fixture-only-口令", "baseUrl":"https://example.invalid"});
        fs::write(&path, original.to_string()).unwrap();
        assert_eq!(read_settings(&path).unwrap(), original);
        save_settings(&path, &original).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("fixture-only"));
        assert!(raw.contains("protectedPassword"));
        assert_eq!(read_settings(&path).unwrap(), original);
        assert!(load_config(&path).is_ok());
    }
}
