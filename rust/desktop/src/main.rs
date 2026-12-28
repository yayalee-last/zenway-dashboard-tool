#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod session;
mod update;
mod windows;

use serde::Deserialize;
use serde_json::{Value, json};
use session::Session;
use std::{
    env, fs,
    io::Write,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{Mutex as AsyncMutex, Notify, RwLock};
use zentao_core::{Kind, save_settings};

struct Widget {
    session: Mutex<Session>,
    polling: AsyncMutex<()>,
    connection: RwLock<()>,
    reschedule: Notify,
    image: Mutex<Option<String>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn log(dir: &Path, event: &str) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join("lifecycle.log");
    if path.metadata().is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = fs::rename(&path, dir.join("lifecycle.previous.log"));
    }
    if let Ok(mut out) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(out, "{} {event}", now());
    }
}

fn main_only(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("窗口无权执行该操作".into());
    }
    Ok(())
}

fn save_position(app: &AppHandle, key: &str, value: Value) {
    if !matches!(key, "bounds" | "ballBounds") {
        return;
    }
    let widget = app.state::<Widget>();
    let mut s = widget.session.lock().unwrap();
    if s.settings[key] == value || s.load_error.is_some() {
        return;
    }
    s.settings[key] = value;
    if s.client.is_some() && save_settings(&s.path, &s.settings).is_err() {
        log(s.path.parent().unwrap(), "position-save-failed");
    }
}

fn preview_items(state: &Value, config: &Value) -> Vec<Value> {
    if config["previewMode"] == "off" {
        return Vec::new();
    }
    let mut rows: Vec<_> = state["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| {
            !matches!(item["status"].as_str(), Some("closed" | "cancel"))
                && !(item["kind"] == "task" && item["status"] == "done")
        })
        .collect();
    rows.sort_by_key(|i| {
        (
            config["sortMode"] == "completed" && i["status"] != "resolved",
            i["pri"].as_u64().unwrap_or(9),
            i["daysUntilDue"].as_i64().unwrap_or(i64::MAX),
        )
    });
    if config["previewMode"] != "all" {
        rows.truncate(3);
    }
    rows.into_iter()
        .map(|i| {
            let urgent = match i["daysUntilDue"].as_i64() {
                Some(..=-1) => "overdue",
                Some(0) => "today",
                Some(1..=3) => "soon",
                _ => "later",
            };
            json!({"id":i["id"], "kind":i["kind"], "name":i["name"], "urgent":urgent})
        })
        .collect()
}

#[test]
fn preview_range_keeps_sort_and_filters_completed_work() {
    let state = json!({"items":[
        {"id":1,"kind":"task","status":"done","pri":1},
        {"id":2,"kind":"bug","status":"closed","pri":1},
        {"id":3,"kind":"task","status":"wait","pri":3},
        {"id":4,"kind":"bug","status":"resolved","pri":2},
        {"id":5,"kind":"task","status":"doing","pri":1},
        {"id":6,"kind":"task","status":"wait","pri":4}
    ]});
    let ids = |mode| {
        preview_items(&state, &json!({"previewMode":mode}))
            .iter()
            .map(|item| item["id"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert!(ids("off").is_empty());
    assert_eq!(ids("top3"), [5, 4, 3]);
    assert_eq!(ids("all"), [5, 4, 3, 6]);
}

fn publish(app: &AppHandle, payload: &Value) {
    let _ = app.emit_to("main", "state", &payload["state"]);
    windows::preview(app, preview_items(&payload["state"], &payload["config"]));
}

async fn refresh(app: &AppHandle) -> Value {
    let widget = app.state::<Widget>();
    let _poll = widget.polling.lock().await;
    let (client, revision) = {
        let s = widget.session.lock().unwrap();
        let Some(client) = s.client.clone() else {
            return s.payload();
        };
        (client, s.revision)
    };
    let read = |kind| {
        let client = client.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(45), client.desktop_list(kind))
                .await
                .map_err(|_| "查询超时，请检查网络".to_string())?
        }
    };
    let (tasks, bugs) = tokio::join!(read(Kind::Task), read(Kind::Bug));
    let payload = {
        let mut s = widget.session.lock().unwrap();
        if s.revision != revision {
            return s.payload();
        }
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        let failed = tasks.is_err() && bugs.is_err();
        for (name, result) in [("任务", tasks), ("缺陷", bugs)] {
            match result {
                Ok((rows, notes)) => {
                    items.extend(rows);
                    warnings.extend(notes);
                }
                Err(err) => warnings.push(format!("{name} · {err}")),
            }
        }
        if failed {
            s.state["ok"] = false.into();
            s.state["error"] = warnings.join(" / ").into();
            s.state["stale"] = true.into();
        } else {
            s.state = json!({"ok":true,"items":items,"at":now(),"warnings":warnings});
        }
        s.payload()
    };
    publish(app, &payload);
    payload
}

#[tauri::command]
async fn boot(window: WebviewWindow, widget: State<'_, Widget>) -> Result<Value, String> {
    main_only(&window)?;
    let s = widget.session.lock().unwrap();
    let mut data = s.payload();
    data["update"] = update::snapshot();
    data["setup"] = (s.client.is_none() || env::args_os().any(|a| a == "--setup")).into();
    let mcp = env::current_exe()
        .map_err(|_| "无法读取程序路径")?
        .with_file_name("zentao-mcp.exe");
    if mcp.is_file() {
        data["mcp"] = json!(mcp);
    }
    Ok(data)
}

#[tauri::command]
async fn reload(window: WebviewWindow, app: AppHandle) -> Result<Value, String> {
    main_only(&window)?;
    Ok(refresh(&app).await)
}

#[tauri::command]
async fn test_config(
    window: WebviewWindow,
    widget: State<'_, Widget>,
    patch: Value,
) -> Result<Value, String> {
    main_only(&window)?;
    let config = session::merge(&widget.session.lock().unwrap().settings, &patch)?;
    let client = session::connect(&config)?;
    let start = Instant::now();
    client.test_connection().await?;
    Ok(json!({"ok":true,"ms":start.elapsed().as_millis() as u64,"baseUrl":client.base_url()}))
}

#[tauri::command]
async fn save_config(
    window: WebviewWindow,
    app: AppHandle,
    widget: State<'_, Widget>,
    patch: Value,
) -> Result<Value, String> {
    main_only(&window)?;
    let (payload, refresh_needed) = {
        let _lock = widget
            .connection
            .try_write()
            .map_err(|_| "有操作正在执行，请稍后保存")?;
        let mut s = widget.session.lock().unwrap();
        s.save(&patch)?;
        (s.payload(), patch.get("baseUrl").is_some())
    };
    windows::configure(&app, &payload["config"]);
    publish(&app, &payload);
    if refresh_needed {
        widget.reschedule.notify_one();
    }
    Ok(payload)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Record {
    Task,
    Bug,
}
impl From<Record> for Kind {
    fn from(value: Record) -> Self {
        match value {
            Record::Task => Self::Task,
            Record::Bug => Self::Bug,
        }
    }
}

fn valid_id(id: u64) -> Result<u64, String> {
    if (1..=9_007_199_254_740_991).contains(&id) {
        Ok(id)
    } else {
        Err("记录编号无效".into())
    }
}

fn client(widget: &Widget, revision: u64) -> Result<std::sync::Arc<zentao_core::Zentao>, String> {
    let s = widget.session.lock().unwrap();
    if s.revision != revision {
        return Err("连接已变更，请刷新后重试".into());
    }
    s.client.clone().ok_or_else(|| "请先设置禅道连接".into())
}

#[tauri::command]
async fn detail(
    window: WebviewWindow,
    widget: State<'_, Widget>,
    kind: Record,
    id: u64,
    revision: u64,
) -> Result<Value, String> {
    main_only(&window)?;
    let data = client(&widget, revision)?
        .desktop_detail(kind.into(), valid_id(id)?)
        .await?;
    client(&widget, revision)?;
    Ok(data)
}

#[tauri::command]
async fn assignees(
    window: WebviewWindow,
    widget: State<'_, Widget>,
    id: u64,
    revision: u64,
) -> Result<Vec<Value>, String> {
    main_only(&window)?;
    let users = client(&widget, revision)?.assignees(valid_id(id)?).await?;
    client(&widget, revision)?;
    Ok(users)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    id: u64,
    action: String,
    payload: Value,
    #[serde(rename = "teamMemberId")]
    team_member_id: Option<u64>,
}

#[tauri::command]
async fn change_record(
    window: WebviewWindow,
    app: AppHandle,
    widget: State<'_, Widget>,
    kind: Record,
    request: Operation,
    revision: u64,
) -> Result<Value, String> {
    main_only(&window)?;
    let _lock = widget.connection.read().await;
    let result = client(&widget, revision)?
        .action(
            kind.into(),
            valid_id(request.id)?,
            &request.action,
            request.payload,
            request.team_member_id,
        )
        .await;
    if result["ok"] == true || result["outcome"] == "rejected" {
        tauri::async_runtime::spawn(async move {
            refresh(&app).await;
        });
    }
    Ok(result)
}

#[tauri::command]
async fn attachment(
    window: WebviewWindow,
    app: AppHandle,
    widget: State<'_, Widget>,
    kind: Record,
    id: u64,
    file_id: u64,
    revision: u64,
) -> Result<Value, String> {
    main_only(&window)?;
    let _lock = widget.connection.read().await;
    let (root, isolated) = {
        let s = widget.session.lock().unwrap();
        (s.path.parent().unwrap().join("attachments"), s.isolated)
    };
    let file = client(&widget, revision)?
        .attachment(kind.into(), valid_id(id)?, valid_id(file_id)?, &root)
        .await?;
    if !isolated {
        app.opener()
            .open_path(file.to_string_lossy().into_owned(), None::<&str>)
            .map_err(|_| "无法打开附件")?;
    }
    Ok(json!({"ok":true}))
}

#[tauri::command]
async fn external(
    window: WebviewWindow,
    app: AppHandle,
    url: String,
    copy_title: Option<String>,
) -> Result<Value, String> {
    main_only(&window)?;
    let parsed = reqwest::Url::parse(&url).map_err(|_| "链接无效")?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || url.len() > 4096
        || url.chars().any(char::is_control)
    {
        return Err("只支持 HTTP 或 HTTPS 网页".into());
    }
    if let Some(title) = copy_title {
        if title.trim().is_empty() || title.len() > 8192 {
            return Err("标题为空或过长".into());
        }
        copy_text(format!("{title}\n{url}"))?;
    } else if !app.state::<Widget>().session.lock().unwrap().isolated {
        app.opener()
            .open_url(parsed.to_string(), None::<&str>)
            .map_err(|_| "无法打开浏览器")?;
    }
    Ok(json!({"ok":true}))
}

fn copy_text(text: String) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clip| clip.set_text(text))
        .map_err(|_| "无法写入剪贴板".into())
}

#[tauri::command]
async fn copy_mcp(window: WebviewWindow, format: String) -> Result<(), String> {
    main_only(&window)?;
    let exe = env::current_exe()
        .map_err(|_| "无法定位程序目录")?
        .with_file_name("zentao-mcp.exe");
    if !exe.is_file() {
        return Err("请把 zentao-mcp.exe 放在挂件旁边".into());
    }
    let path = exe.to_str().ok_or("程序路径无效")?;
    match format.as_str() {
        "json" => copy_text(serde_json::to_string_pretty(&json!({"mcpServers":{"zentao":{"command":path,"args":[],"env":{"ZENTAO_MCP_ALLOW_WRITE":"0"}}}})).unwrap()),
        "toml" => copy_text(format!("[mcp_servers.zentao]\ncommand = {}\nenv = {{ ZENTAO_MCP_ALLOW_WRITE = \"0\" }}", json!(path))),
        _ => Err("不支持的客户端格式".into()),
    }
}

#[tauri::command]
async fn image(
    window: WebviewWindow,
    app: AppHandle,
    widget: State<'_, Widget>,
    src: Option<String>,
) -> Result<Value, String> {
    if window.label() == "image" && src.is_none() {
        return Ok(json!(widget.image.lock().unwrap().take()));
    }
    main_only(&window)?;
    let src = src.ok_or("图片无效")?;
    if src.len() > 6 * 1024 * 1024
        || !["png", "jpeg", "gif", "webp", "bmp"]
            .iter()
            .any(|m| src.starts_with(&format!("data:image/{m};base64,")))
    {
        return Err("仅支持预览已加载的内联图片".into());
    }
    if let Some(view) = app.get_webview_window("image") {
        view.emit_to("image", "image-content", src)
            .map_err(|_| "无法显示图片")?;
        let _ = view.set_focus();
    } else {
        *widget.image.lock().unwrap() = Some(src);
        WebviewWindowBuilder::new(
            &app,
            "image",
            WebviewUrl::App("renderer/image-preview.html".into()),
        )
        .title("图片预览 · 禅道挂件")
        .inner_size(900.0, 680.0)
        .center()
        .on_navigation(|url| url.as_str() == "http://tauri.localhost/renderer/image-preview.html")
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .build()
        .map_err(|_| "无法创建预览窗口")?;
    }
    Ok(json!({"ok":true}))
}

#[tauri::command]
async fn window_action(
    window: WebviewWindow,
    app: AppHandle,
    action: String,
    payload: Value,
) -> Result<Value, String> {
    if window.label() == "image" && action == "close-image" {
        window.close().map_err(|_| "关闭图片失败")?;
        return Ok(Value::Null);
    }
    windows::handle(&app, window.label(), &action, payload)
}

#[tauri::command]
async fn updater(window: WebviewWindow, app: AppHandle, action: String) -> Result<Value, String> {
    main_only(&window)?;
    if app.state::<Widget>().session.lock().unwrap().isolated {
        return Err("隔离测试不访问更新服务".into());
    }
    update::handle(&app, &action).await
}

fn timers(app: AppHandle) {
    let polling = app.clone();
    tauri::async_runtime::spawn(async move {
        let widget = polling.state::<Widget>();
        loop {
            refresh(&polling).await;
            let interval = widget.session.lock().unwrap().settings["intervalSec"]
                .as_u64()
                .unwrap_or(180)
                .clamp(30, 86400);
            tokio::select! {
                _ = widget.reschedule.notified() => {},
                _ = tokio::time::sleep(Duration::from_secs(interval)) => {},
            }
        }
    });
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(8)).await;
        loop {
            let check = {
                let widget = app.state::<Widget>();
                let s = widget.session.lock().unwrap();
                !s.isolated && s.settings["autoUpdate"] == true
            };
            if check {
                let _ = update::handle(&app, "check").await;
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

fn main() {
    let session = Session::load().expect("无法初始化挂件配置目录");
    let setup = session.client.is_none() || env::args_os().any(|a| a == "--setup");
    let background = !setup && env::args_os().any(|a| a == "--background");
    let log_dir = session.path.parent().unwrap().to_path_buf();
    log(&log_dir, "start");
    let config = session.public_config();
    let mut builder = tauri::Builder::default();
    // An isolated UI test must never forward its startup to the user's running widget.
    if !session.isolated {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            let action = if args.iter().any(|a| a == "--setup") {
                "settings"
            } else {
                "show"
            };
            let _ = windows::handle(app, "main", action, Value::Null);
        }));
    }
    let app = builder
        .plugin(tauri_plugin_opener::init())
        .manage(Widget {
            session: Mutex::new(session),
            polling: AsyncMutex::new(()),
            connection: RwLock::new(()),
            reschedule: Notify::new(),
            image: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            boot,
            reload,
            test_config,
            save_config,
            detail,
            assignees,
            change_record,
            attachment,
            external,
            copy_mcp,
            image,
            window_action,
            updater
        ])
        .setup(move |app| {
            windows::setup(app.handle(), &config, setup, background)?;
            timers(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("无法启动禅道挂件");
    app.run(move |_, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            log(&log_dir, "exit");
        }
    });
}
