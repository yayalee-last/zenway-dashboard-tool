mod package;
mod release;

use serde_json::{Value, json};
use std::{
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{sync::oneshot, task::spawn_blocking};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct State {
    checking: bool,
    checked_at: Option<u128>,
    available: Option<release::Update>,
    percent: Option<u8>,
    cancel: Option<oneshot::Sender<()>>,
    error: Option<String>,
}

impl State {
    fn payload(&self) -> Value {
        let update = self.available.as_ref();
        json!({
            "current": CURRENT, "checking": self.checking, "checkedAt": self.checked_at,
            "latest": update.map(|u| format!("v{}", u.version)), "hasUpdate": update.is_some(),
            "notes": update.map_or("", |u| &u.notes), "error": self.error,
            "downloading": self.percent.is_some(), "percent": self.percent,
            "canCancel": self.cancel.is_some(),
        })
    }

    fn notify(&self, app: &AppHandle) -> Value {
        let payload = self.payload();
        let _ = app.emit_to("main", "update", &payload);
        payload
    }

    fn busy(&self) -> bool {
        self.checking || self.percent.is_some()
    }
}

pub fn snapshot() -> Value {
    STATE.lock().unwrap().payload()
}

async fn check(app: &AppHandle) -> Value {
    {
        let mut state = STATE.lock().unwrap();
        if state.busy() {
            return state.payload();
        }
        state.checking = true;
        state.error = None;
        state.notify(app);
    }
    let result = release::check().await;
    let mut state = STATE.lock().unwrap();
    state.checking = false;
    state.checked_at = Some(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    );
    state.available = match result {
        Ok(update) => update,
        Err(error) => {
            state.error = Some(error);
            None
        }
    };
    state.notify(app)
}

async fn install(app: &AppHandle) -> Value {
    let (sender, receiver) = oneshot::channel();
    let update = {
        let mut state = STATE.lock().unwrap();
        if state.busy() {
            return json!({"ok": false, "error": "正在检查或安装更新"});
        }
        let Some(update) = state.available.clone() else {
            return json!({"ok": false, "error": "没有可用的 Rust 更新包"});
        };
        state.cancel = Some(sender);
        state.percent = Some(0);
        state.error = None;
        state.notify(app);
        update
    };

    let download = async {
        let dir = spawn_blocking(package::installed_dir)
            .await
            .map_err(|_| "无法检查安装目录")??;
        let bytes = update
            .download(|percent| {
                let mut state = STATE.lock().unwrap();
                if state.cancel.is_some() && state.percent != Some(percent) {
                    state.percent = Some(percent);
                    state.notify(app);
                }
            })
            .await?;
        Ok::<_, String>((dir, bytes))
    };
    let result = tokio::select! {
        biased;
        _ = receiver => Err("已取消更新下载".into()),
        result = download => result,
    };
    // Serialize the last download chunk with cancel, including cancellation
    // received while hashing. No helper may start after an accepted cancel.
    {
        let mut state = STATE.lock().unwrap();
        if state.cancel.take().is_none() {
            state.percent = None;
            state.notify(app);
            return json!({"ok": false, "cancelled": true, "error": "已取消更新下载"});
        }
        if result.is_ok() {
            state.percent = Some(100);
            state.notify(app);
        }
    }
    let prepared = match result {
        Err(error) => Err(error),
        Ok((dir, bytes)) => {
            let log = app.path().app_log_dir();
            spawn_blocking(move || {
                let log = log.map_err(|_| "无法定位更新日志目录")?;
                std::fs::create_dir_all(&log).map_err(|_| "无法创建更新日志目录")?;
                package::prepare(&dir, bytes, &update.version, &log.join("rust-update.log"))
            })
            .await
            .unwrap_or_else(|_| Err("无法准备更新".into()))
        }
    };
    if let Err(error) = prepared {
        let mut state = STATE.lock().unwrap();
        state.percent = None;
        state.error = Some(error);
        state.notify(app);
        return json!({"ok": false, "error": state.error});
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        app.exit(0);
    });
    json!({"ok": true})
}

pub async fn handle(app: &AppHandle, action: &str) -> Result<Value, String> {
    match action {
        "check" => Ok(check(app).await),
        "install" => Ok(install(app).await),
        "cancel" => {
            let mut state = STATE.lock().unwrap();
            if let Some(sender) = state.cancel.take() {
                let _ = sender.send(());
                state.notify(app);
                Ok(json!({"ok": true}))
            } else {
                Ok(json!({"ok": false, "error": "当前没有可取消的下载"}))
            }
        }
        _ => Err("未知更新操作".into()),
    }
}
