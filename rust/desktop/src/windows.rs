//! All three webviews stay local. The renderer can ask to drag its own window,
//! but never supplies a window handle, screen coordinate, URL or native command.
mod layout;
mod native;

use layout::{Hover, Point, Rect, WorkArea};
use serde_json::{Value, json};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, Monitor, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::NewWindowResponse,
};

const MAIN: &str = "main";
const BALL: &str = "ball";
const PREVIEW: &str = "preview";
const SAVE_DELAY: Duration = Duration::from_millis(300);

type Result<T = ()> = std::result::Result<T, String>;

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Options {
    resident: bool,
    pin: bool,
    preview: bool,
    right: bool,
}

impl Options {
    fn read(config: &Value) -> Self {
        Self {
            resident: config["displayMode"] == "panel",
            pin: config["alwaysOnTop"] != false,
            preview: config["showTopThree"] == true,
            right: config["previewSide"] == "right",
        }
    }
}

fn saved(bounds: &Value) -> Option<Point> {
    let coordinate = |key: &str| i32::try_from(bounds[key].as_i64()?).ok();
    Some((coordinate("x")?, coordinate("y")?))
}

fn selected_item(items: &[Value], payload: &Value) -> Result<Value> {
    let id = payload["id"].as_u64().ok_or("无效的待办编号")?;
    let kind = payload["kind"].as_str().ok_or("无效的待办类型")?;
    let item = items
        .iter()
        .find(|i| i["id"] == id && i["kind"] == kind)
        .ok_or("该待办已不在预览中")?;
    Ok(json!({"id": item["id"], "kind": item["kind"]}))
}

fn work(monitor: Monitor) -> WorkArea {
    let area = monitor.work_area();
    WorkArea {
        rect: Rect {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width as i32,
            height: area.size.height as i32,
        },
        scale: monitor.scale_factor(),
    }
}

fn screen(app: &AppHandle, point: Option<Point>) -> Result<WorkArea> {
    if let Some((x, y)) = point
        && let Some(monitor) = app.monitor_from_point(x.into(), y.into()).map_err(error)?
    {
        return Ok(work(monitor));
    }
    app.primary_monitor()
        .map_err(error)?
        .map(work)
        .ok_or_else(|| "未找到显示器".into())
}

fn window(app: &AppHandle, label: &str) -> Result<WebviewWindow> {
    app.get_webview_window(label)
        .ok_or_else(|| format!("窗口 {label} 不可用"))
}

// Native callbacks can be reentrant inside SetWindowPos. Only signal work here,
// never take the controller lock or create a webview inside a window callback.
#[derive(Default)]
struct Signals {
    close: AtomicBool,
    reflow: AtomicBool,
    moved: AtomicBool,
    stopped: AtomicBool,
}

struct Widget {
    options: Options,
    last_area: Option<WorkArea>,
    open: bool,
    height: i32,
    resident: Point,
    ball: Rect,
    panel: Rect,
    save_after: Option<Instant>,
    hover: Hover,
    ready: bool,
    items: Vec<Value>,
}

impl Widget {
    fn show_preview(&self) -> bool {
        !self.options.resident
            && !self.open
            && self.options.preview
            && self.ready
            && !self.items.is_empty()
    }

    fn send_items(&self, app: &AppHandle) -> Result {
        if self.ready && self.options.preview {
            app.emit_to(PREVIEW, "preview-items", &self.items)
                .map_err(error)?;
        }
        Ok(())
    }

    // Keep the resident origin independent of the temporary ball-docked panel.
    fn layout(&mut self, app: &AppHandle, focus: bool) -> Result {
        if self.last_area.is_none() {
            // WebView2 can pump the first IPC calls while setup is still building
            // the other webviews. The initial layout replays the pending state.
            return Ok(());
        }
        let main = window(app, MAIN)?;
        let ball = app.get_webview_window(BALL);
        let area = if self.save_after.is_some() {
            // During a drag, select the monitor covering most of the window even
            // if the upper left corner is still on the neighbouring monitor.
            let active = if self.options.resident {
                Some(&main)
            } else {
                ball.as_ref()
            };
            active
                .map(|w| w.current_monitor())
                .transpose()
                .map_err(error)?
                .flatten()
                .map(work)
        } else {
            None
        };
        let area = match area {
            Some(area) => area,
            None => screen(app, Some(self.origin()))?,
        };
        self.last_area = Some(area);
        if self.options.resident {
            if let Some(ball) = ball.as_ref() {
                native::hide(ball)?;
            }
            self.panel = area.panel(Some(self.resident), self.height);
            self.resident = self.panel.origin();
        } else {
            self.ball = area.ball(Some(self.ball.origin()));
            if let Some(ball) = ball.as_ref() {
                native::present(ball, self.ball, true, false)?;
            }
        }
        self.display_panel(app, area, focus)
    }

    fn origin(&self) -> Point {
        if self.options.resident {
            self.resident
        } else {
            self.ball.origin()
        }
    }

    fn display_panel(&mut self, app: &AppHandle, area: WorkArea, focus: bool) -> Result {
        let main = window(app, MAIN)?;
        if !self.options.resident {
            self.panel = area.beside(self.ball, area.panel(None, self.height), false, 0);
        }
        if !self.open {
            native::hide(&main)?;
        }
        if let Some(preview) = app.get_webview_window(PREVIEW) {
            if self.show_preview() && app.get_webview_window(BALL).is_some() {
                let bounds = area.beside(
                    self.ball,
                    area.preview(self.items.len()),
                    self.options.right,
                    6,
                );
                native::present(&preview, bounds, true, false)?;
            } else {
                native::hide(&preview)?;
            }
        }
        if self.open {
            native::present(&main, self.panel, self.options.pin, focus)?;
        }
        Ok(())
    }

    fn set_open(&mut self, app: &AppHandle, open: bool) -> Result {
        self.open = open;
        self.hover.reset(false);
        self.layout(app, open)
    }

    fn configure(&mut self, app: &AppHandle, options: Options) -> Result {
        if self.options == options {
            return Ok(());
        }
        if self.options.resident != options.resident {
            self.flush(app);
            self.hover.reset(self.open);
            if options.resident {
                self.open = true;
            }
        }
        self.options = options;
        self.send_items(app)?;
        self.layout(app, false)
    }

    fn flush(&mut self, app: &AppHandle) {
        if self.save_after.take().is_none() {
            return;
        }
        let (key, (x, y)) = if self.options.resident {
            ("bounds", self.resident)
        } else {
            ("ballBounds", self.ball.origin())
        };
        crate::save_position(app, key, json!({ "x": x, "y": y }));
    }

    fn moved(&mut self, app: &AppHandle, now: Instant) -> Result {
        let active = if self.options.resident { MAIN } else { BALL };
        let Some(source) = app.get_webview_window(active) else {
            return Ok(());
        };
        let pos = source.outer_position().map_err(error)?;
        let point = (pos.x, pos.y);
        if point != self.origin() {
            self.save_after = Some(now + SAVE_DELAY);
            if self.options.resident {
                self.resident = point;
            } else {
                self.ball.x = pos.x;
                self.ball.y = pos.y;
                // Follow the drag without constraining the ball until the user stops.
                if let Some(monitor) = source.current_monitor().map_err(error)? {
                    self.display_panel(app, work(monitor), false)?;
                }
            }
        } else if self.open && !self.options.resident {
            // A manually dragged expanded panel stays interactive until it redocks.
            let pos = window(app, MAIN)?.outer_position().map_err(error)?;
            self.panel.x = pos.x;
            self.panel.y = pos.y;
        }
        Ok(())
    }

    fn tick(&mut self, app: &AppHandle, check_display: bool) -> Result {
        let now = Instant::now();
        let signals = app.state::<Signals>();
        if signals.close.swap(false, Ordering::Relaxed) {
            self.set_open(app, false)?;
        }
        if self.save_after.is_some_and(|time| now >= time) {
            self.layout(app, false)?;
            self.flush(app);
        }
        if self.save_after.is_none()
            && (signals.reflow.swap(false, Ordering::Relaxed)
                || (check_display && self.last_area != Some(screen(app, Some(self.origin()))?)))
        {
            // Unplugging a monitor or moving the taskbar need not generate a move event.
            self.layout(app, false)?;
        }
        if !self.options.resident {
            let cursor = app.cursor_position().map_err(error)?;
            let point = (cursor.x as i32, cursor.y as i32);
            let open = self.hover.next(
                now,
                self.open,
                self.ball.contains(point),
                self.open && self.panel.contains(point),
            );
            if open != self.open {
                self.open = open;
                self.layout(app, false)?;
            }
        }
        Ok(())
    }

    fn command(&mut self, app: &AppHandle, label: &str, action: &str, payload: Value) -> Result {
        match (label, action) {
            (MAIN, "resize") => {
                let height = payload.as_f64().ok_or("窗口高度必须是数字")?;
                self.height = height.round() as i32;
                self.layout(app, false)
            }
            (MAIN, "hide") => self.set_open(app, false),
            (MAIN, "dialog") => {
                self.hover
                    .set_dialog(payload.as_bool().ok_or("弹窗状态必须是布尔值")?);
                Ok(())
            }
            (MAIN | BALL, "drag") => {
                let source = window(app, label)?;
                if !source.is_visible().map_err(error)? {
                    return Err("窗口未显示".into());
                }
                source.start_dragging().map_err(error)
            }
            (PREVIEW, "preview-ready") => {
                self.ready = true;
                self.send_items(app)?;
                self.layout(app, false)
            }
            (PREVIEW, "preview-open") => {
                if !self.show_preview() || !window(app, PREVIEW)?.is_visible().map_err(error)? {
                    return Err("预览未显示".into());
                }
                let selected = selected_item(&self.items, &payload)?;
                self.set_open(app, true)?;
                app.emit_to(MAIN, "open-item", selected).map_err(error)
            }
            (MAIN, "show") => self.set_open(app, true),
            (MAIN, "settings") => {
                self.set_open(app, true)?;
                app.emit_to(MAIN, "open-settings", ()).map_err(error)
            }
            _ => Err("不允许此窗口操作".into()),
        }
    }
}

fn create(app: &AppHandle, label: &'static str) -> Result {
    let (page, title, width, height) = match label {
        MAIN => ("renderer/index.html", "禅道挂件", 380., 580.),
        BALL => ("renderer/floating-ball.html", "禅道悬浮球", 64., 64.),
        PREVIEW => ("renderer/floating-preview.html", "禅道常驻待办", 280., 152.),
        _ => return Err("未知窗口".into()),
    };
    let origin = if cfg!(windows) {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    };
    let allowed = format!("{origin}{page}");
    let view = WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(title)
        .inner_size(width, height)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .focusable(label == MAIN)
        .always_on_top(label != MAIN)
        .on_navigation(move |url| url.as_str() == allowed)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
        .map_err(error)?;
    let app = app.clone();
    view.on_window_event(move |event| {
        let signals = app.state::<Signals>();
        match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if label == MAIN {
                    signals.close.store(true, Ordering::Relaxed);
                }
            }
            WindowEvent::Moved(_) if label != PREVIEW => {
                signals.moved.store(true, Ordering::Relaxed)
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Focused(false) => {
                signals.reflow.store(true, Ordering::Relaxed);
            }
            WindowEvent::Destroyed if label == MAIN => {
                signals.stopped.store(true, Ordering::Relaxed)
            }
            _ => {}
        }
    });
    Ok(())
}

// Serialize changes from asynchronous IPC, polling and tray callbacks on the UI
// thread. Tauri executes run_on_main_thread inline when already on that thread.
fn on_ui(
    app: &AppHandle,
    f: impl FnOnce(&mut Widget, &AppHandle) -> Result + Send + 'static,
) -> Result {
    let (tx, rx) = mpsc::sync_channel(1);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let result = (|| {
            let state = handle
                .try_state::<Mutex<Widget>>()
                .ok_or("窗口尚未初始化")?;
            let mut widget = state.try_lock().map_err(|_| "窗口状态不可用")?;
            // Capture the final native move before a resize, hide or mode switch
            // can replace it with a programmatic position.
            if handle
                .state::<Signals>()
                .moved
                .swap(false, Ordering::Relaxed)
                && widget.last_area.is_some()
                && (!widget.options.resident || widget.open)
            {
                widget.moved(&handle, Instant::now())?;
            }
            f(&mut widget, &handle)
        })();
        let _ = tx.send(result);
    })
    .map_err(error)?;
    rx.recv().map_err(error)?
}

fn report(result: Result) {
    if let Err(e) = result {
        eprintln!("窗口操作失败 {e}");
    }
}

fn tray(app: &AppHandle) -> Result {
    let menu = MenuBuilder::new(app)
        .text("toggle", "显示 / 收起面板")
        .text("refresh", "立即刷新")
        .text("settings", "设置…")
        .separator()
        .text(
            "update",
            format!("检查更新（当前 v{}）", app.package_info().version),
        )
        .text("exit", "退出")
        .build()
        .map_err(error)?;
    let icon = app.default_window_icon().ok_or("未配置托盘图标")?;
    TrayIconBuilder::with_id("widget")
        .icon(icon.clone())
        .tooltip("禅道挂件")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                report(on_ui(tray.app_handle(), |w, app| w.set_open(app, !w.open)));
            }
        })
        .on_menu_event(|app, event| {
            report(on_ui(app, move |w, app| match event.id.as_ref() {
                "toggle" => w.set_open(app, !w.open),
                "refresh" => app.emit_to(MAIN, "refresh", ()).map_err(error),
                "settings" => w.command(app, MAIN, "settings", Value::Null),
                "update" => {
                    w.set_open(app, true)?;
                    app.emit_to(MAIN, "open-update", ()).map_err(error)
                }
                "exit" => {
                    app.state::<Signals>()
                        .stopped
                        .store(true, Ordering::Relaxed);
                    w.flush(app);
                    app.exit(0);
                    Ok(())
                }
                _ => Ok(()),
            }));
        })
        .build(app)
        .map_err(error)?;
    Ok(())
}

fn track(app: AppHandle) {
    let mut last_check = Instant::now();
    let mut failed = false;
    loop {
        std::thread::sleep(Duration::from_millis(64));
        if app.state::<Signals>().stopped.load(Ordering::Relaxed)
            || app.get_webview_window(MAIN).is_none()
        {
            break;
        }
        // Build replacement webviews off the native event callback. Keep the same
        // controller, hover/dialog state and single timer across a recovery.
        let check = last_check.elapsed() >= Duration::from_secs(2);
        if check {
            last_check = Instant::now();
            for label in [BALL, PREVIEW] {
                if app.get_webview_window(label).is_none() {
                    if label == PREVIEW {
                        report(on_ui(&app, |w, _| {
                            w.ready = false;
                            Ok(())
                        }));
                    }
                    report(create(&app, label));
                    app.state::<Signals>().reflow.store(true, Ordering::Relaxed);
                }
            }
        }
        let result = on_ui(&app, move |w, app| w.tick(app, check));
        if result.is_err() && !failed {
            report(result);
            failed = true;
        } else if result.is_ok() {
            failed = false;
        }
    }
}

pub fn setup(app: &AppHandle, config: &Value, show_settings: bool, background: bool) -> Result {
    let options = Options::read(config);
    let ball_pos = saved(&config["ballBounds"]).or_else(|| saved(&config["ballPosition"]));
    let panel_pos = saved(&config["bounds"]);
    let ball = screen(app, ball_pos)?.ball(ball_pos);
    let panel = screen(app, panel_pos)?.panel(panel_pos, 580);
    app.manage(Signals::default());
    app.manage(Mutex::new(Widget {
        options,
        last_area: None,
        open: (show_settings || options.resident) && !background,
        height: 580,
        resident: panel.origin(),
        ball,
        panel,
        save_after: None,
        hover: Hover::default(),
        ready: false,
        items: Vec::new(),
    }));
    create(app, MAIN)?;
    create(app, BALL)?;
    create(app, PREVIEW)?;
    tray(app)?;
    on_ui(app, move |w, app| {
        w.last_area = Some(screen(app, Some(w.origin()))?);
        w.layout(app, show_settings && !background)
    })?;
    let app = app.clone();
    std::thread::Builder::new()
        .name("widget-pointer".into())
        .spawn(move || track(app))
        .map_err(error)?;
    Ok(())
}

pub fn configure(app: &AppHandle, config: &Value) {
    let options = Options::read(config);
    report(on_ui(app, move |w, app| w.configure(app, options)));
}

pub fn preview(app: &AppHandle, mut items: Vec<Value>) {
    items.truncate(3);
    report(on_ui(app, move |w, app| {
        if w.items == items {
            return Ok(());
        }
        w.items = items;
        w.send_items(app)?;
        w.layout(app, false)
    }));
}

pub fn handle(app: &AppHandle, label: &str, action: &str, payload: Value) -> Result<Value> {
    let label = label.to_owned();
    let action = action.to_owned();
    on_ui(app, move |w, app| w.command(app, &label, &action, payload))?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_only_opens_current_typed_ids_and_forwards_no_extra_fields() {
        let items = [json!({"id": 7, "kind": "bug", "name": "示例"})];
        assert_eq!(
            selected_item(&items, &json!({"id": 7, "kind": "bug", "url": "ignored"})).unwrap(),
            json!({"id": 7, "kind": "bug"})
        );
        for payload in [
            json!({"id": 7, "kind": "task"}),
            json!({"id": 8, "kind": "bug"}),
            json!({"id": "7", "kind": "bug"}),
            Value::Null,
        ] {
            assert!(selected_item(&items, &payload).is_err());
        }
    }
}
