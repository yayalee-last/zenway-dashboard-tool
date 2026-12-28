use std::{env, path::PathBuf, sync::Arc};

use reqwest::Url;
use serde_json::{Value, json};
use zentao_core::{Zentao, default_config_path, read_settings, save_settings};

pub struct Session {
    pub settings: Value,
    pub state: Value,
    pub client: Option<Arc<Zentao>>,
    pub path: PathBuf,
    pub isolated: bool,
    pub revision: u64,
    pub load_error: Option<String>,
}

fn defaults() -> Value {
    json!({
        "baseUrl":"", "account":"", "password":"", "urlMode":"get",
        "alwaysOnTop":true, "autoLaunch":false, "autoUpdate":true, "intervalSec":180,
        "displayMode":"ball", "previewMode":"top3", "previewSide":"left", "sortMode":"priority"
    })
}

fn normalise(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(String::new());
    }
    let raw = if input.contains("://") {
        input.into()
    } else {
        format!("http://{input}")
    };
    let mut url = Url::parse(&raw).map_err(|_| "禅道地址格式错误")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("请填写不含凭据的 HTTP 或 HTTPS 部署地址".into());
    }
    url.set_fragment(None);
    url.set_query(None);
    let last = url
        .path()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_lowercase();
    if [".html", ".htm", ".php", ".jsp", ".aspx"]
        .iter()
        .any(|ext| last.ends_with(ext))
    {
        url.path_segments_mut().unwrap().pop_if_empty().pop();
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn string(value: &Value, max: usize) -> Result<&str, String> {
    value
        .as_str()
        .filter(|s| s.len() <= max && !s.contains('\0'))
        .ok_or_else(|| "设置字段无效或过长".into())
}

pub fn merge(settings: &Value, patch: &Value) -> Result<Value, String> {
    let mut next = settings.clone();
    for (key, value) in patch.as_object().ok_or("无效设置")? {
        next[key] = match key.as_str() {
            "baseUrl" => normalise(string(value, 2048)?)?.into(),
            "account" => string(value, 256)?.trim().into(),
            "password" if string(value, 4096)?.is_empty() => continue,
            "password" => value.clone(),
            "intervalSec" if value.as_u64().is_some_and(|s| (30..=86400).contains(&s)) => {
                value.clone()
            }
            "autoLaunch" | "autoUpdate" | "alwaysOnTop" if value.is_boolean() => value.clone(),
            "previewMode" if matches!(value.as_str(), Some("off" | "top3" | "all")) => {
                value.clone()
            }
            "urlMode" if matches!(value.as_str(), Some("get" | "path")) => value.clone(),
            "displayMode" if matches!(value.as_str(), Some("ball" | "panel")) => value.clone(),
            "previewSide" if matches!(value.as_str(), Some("left" | "right")) => value.clone(),
            "sortMode" if matches!(value.as_str(), Some("priority" | "completed")) => value.clone(),
            _ => return Err("设置项不合法，请检查刷新间隔及其他选项".into()),
        };
    }
    let changed = ["baseUrl", "account"]
        .iter()
        .any(|k| next[*k] != settings[*k]);
    if changed && patch["password"].as_str().is_none_or(str::is_empty) {
        return Err("更换地址或账号时请重新输入密码".into());
    }
    Ok(next)
}

pub fn connect(settings: &Value) -> Result<Arc<Zentao>, String> {
    let config = serde_json::from_value(settings.clone()).map_err(|_| "禅道配置格式错误")?;
    Zentao::new(config).map(Arc::new)
}

fn auto_launch(enabled: bool) -> Result<(), String> {
    use winreg::{RegKey, enums::*};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            KEY_SET_VALUE,
        )
        .map_err(|_| "无法访问当前用户启动项")?;
    if enabled {
        let exe = env::current_exe().map_err(|_| "无法确定程序位置")?;
        key.set_value(
            "ZentaoWidgetRust",
            &format!("\"{}\" --background", exe.display()),
        )
        .map_err(|_| "无法设置开机启动".into())
    } else {
        match key.delete_value("ZentaoWidgetRust") {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("无法移除开机启动项".into()),
        }
    }
}

impl Session {
    pub fn load() -> Result<Self, String> {
        let override_dir = env::var_os("ZENTAO_WIDGET_HOME");
        let isolated = override_dir.is_some();
        let path = match override_dir {
            Some(dir) => PathBuf::from(dir).join("config.json"),
            None => default_config_path()?,
        };
        if !path.is_absolute() {
            return Err("配置目录必须为绝对路径".into());
        }
        let mut settings = defaults();
        let mut load_error = None;
        if path.try_exists().map_err(|_| "无法检查配置文件")? {
            match read_settings(&path) {
                Ok(data) => {
                    if data["previewMode"].is_null() && data["showTopThree"] == false {
                        settings["previewMode"] = "off".into();
                    }
                    for key in defaults()
                        .as_object()
                        .unwrap()
                        .keys()
                        .map(String::as_str)
                        .chain(["bounds", "ballBounds", "timeoutMs", "concurrency"])
                    {
                        if let Some(value) = data.get(key) {
                            settings[key] = value.clone();
                        }
                    }
                }
                Err(error) => load_error = Some(error),
            }
        }
        let client = connect(&settings).ok();
        let state = json!({"items":[], "at":0, "needSetup":client.is_none(), "error":load_error});
        Ok(Self {
            settings,
            state,
            client,
            path,
            isolated,
            revision: 0,
            load_error,
        })
    }

    pub fn public_config(&self) -> Value {
        let mut data = self.settings.clone();
        data["hasPassword"] = data["password"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            .into();
        data.as_object_mut().unwrap().remove("password");
        data["revision"] = self.revision.into();
        data
    }

    pub fn payload(&self) -> Value {
        json!({"config": self.public_config(), "state": self.state})
    }

    pub fn save(&mut self, patch: &Value) -> Result<(), String> {
        if self.load_error.is_some() && self.path.exists() {
            return Err("现有配置无法读取，请备份配置后再修复，未覆盖原文件".into());
        }
        let next = merge(&self.settings, patch)?;
        let changed = ["baseUrl", "account", "password", "urlMode"]
            .iter()
            .any(|key| self.settings[*key] != next[*key]);
        let client = if changed || self.client.is_none() {
            Some(connect(&next)?)
        } else {
            self.client.clone()
        };
        let startup_changed = !self.isolated && next["autoLaunch"] != self.settings["autoLaunch"];
        if startup_changed {
            auto_launch(next["autoLaunch"] == true)?;
        }
        if let Err(error) = save_settings(&self.path, &next) {
            if startup_changed {
                let _ = auto_launch(self.settings["autoLaunch"] == true);
            }
            return Err(error);
        }
        if changed {
            self.revision += 1;
            self.state = json!({"items":[], "at":0});
        }
        self.settings = next;
        self.client = client;
        self.load_error = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_mode_defaults_to_three_and_validates_settings() {
        let cfg = defaults();
        assert_eq!(cfg["previewMode"], "top3");
        for mode in ["off", "top3", "all"] {
            let next = merge(&cfg, &json!({"previewMode":mode})).unwrap();
            assert_eq!(next["previewMode"], mode);
        }
        assert!(merge(&cfg, &json!({"previewMode":true})).is_err());
    }

    #[test]
    fn saved_password_is_bound_to_the_original_server_and_account() {
        let cfg = merge(&defaults(), &json!({"baseUrl":"https://example.invalid/z/index.php?m=my", "account":"me", "password":"fixture"})).unwrap();
        assert_eq!(cfg["baseUrl"], "https://example.invalid/z");
        assert!(
            merge(
                &cfg,
                &json!({"baseUrl":"https://other.invalid", "password":""})
            )
            .is_err()
        );
        assert!(merge(&cfg, &json!({"account":"other"})).is_err());
        assert!(merge(&cfg, &json!({"password":"", "intervalSec":180})).is_ok());
        assert!(merge(&cfg, &json!({"baseUrl":"file:///a", "password":"x"})).is_err());
        assert!(merge(&cfg, &json!({"protectedPassword":"x"})).is_err());
    }
}
