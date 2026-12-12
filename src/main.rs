// CW Inject by W1VE
// A Tauri shell around the Win32 CAT relay with DTR/RTS CW key injection.

#![windows_subsystem = "windows"]

mod serial;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tauri::image::Image;
use tauri::menu::{Menu, MenuBuilder, MenuItem, SubmenuBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Last key state shown in the tray, so the icon changes only on an edge.
static KEY_DOWN: AtomicBool = AtomicBool::new(false);

/// An action asked for by the File menu, until the window reads it.
static MENU_ACTION: Mutex<Option<String>> = Mutex::new(None);

/// Startup trace, for when there is no console to read.
fn trace(msg: &str) {
    use std::io::Write;
    let path = std::env::temp_dir().join("cw-inject.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{}", msg);
    }
}

/// Push one log line to the window.
fn emit_log(text: String) {
    if let Some(app) = APP.get() {
        let _ = app.emit("log", text);
    }
}

fn emit_state(running: bool) {
    if let Some(app) = APP.get() {
        let _ = app.emit("state", running);
    }
}

/// The log lines kept in memory. The window asks for the lines it has not seen
/// yet, so the log does not depend on the event system.
const LOG_KEEP: usize = 2000;

struct LogBuf {
    /// Number of the first line in `lines`.
    base: u64,
    lines: VecDeque<String>,
}

impl LogBuf {
    fn push(&mut self, text: String) {
        self.lines.push_back(text);
        while self.lines.len() > LOG_KEEP {
            self.lines.pop_front();
            self.base += 1;
        }
    }
}

struct Link {
    engine: Mutex<Option<serial::Engine>>,
    log: serial::LogFn,
    buf: Arc<Mutex<LogBuf>>,
}

#[derive(serde::Serialize)]
struct LogPage {
    /// Number of the first line in `lines`. Lines before it are gone.
    start: u64,
    lines: Vec<String>,
}

#[tauri::command]
fn list_ports() -> Vec<String> {
    serial::list_ports()
}

/// Saved ports, in the order radio, cat, key. Empty string means "not saved".
#[tauri::command]
fn saved_ports() -> Vec<String> {
    serial::load_settings()
        .iter()
        .map(|p| p.clone().unwrap_or_default())
        .collect()
}

#[tauri::command]
fn log_since(link: tauri::State<Link>, from: u64) -> LogPage {
    let buf = match link.buf.lock() {
        Ok(b) => b,
        Err(_) => {
            return LogPage {
                start: 0,
                lines: Vec::new(),
            }
        }
    };
    let first = from.max(buf.base);
    let skip = (first - buf.base) as usize;
    LogPage {
        start: first,
        lines: buf.lines.iter().skip(skip).cloned().collect(),
    }
}

#[tauri::command]
fn saved_baud() -> u32 {
    serial::load_baud()
}

#[tauri::command]
fn key_state() -> bool {
    KEY_DOWN.load(Ordering::SeqCst)
}

#[tauri::command]
fn take_menu_action() -> Option<String> {
    MENU_ACTION.lock().ok().and_then(|mut slot| slot.take())
}

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
fn open_url(url: String) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")) {
        return false;
    }
    serial::open_link(&url)
}

#[tauri::command]
fn js_report(text: String) {
    trace(&text);
}

#[tauri::command]
fn is_running(link: tauri::State<Link>) -> bool {
    link.engine
        .lock()
        .map(|e| e.is_some())
        .unwrap_or(false)
}

#[tauri::command]
fn start(
    app: AppHandle,
    link: tauri::State<Link>,
    radio: String,
    cat: String,
    key: String,
    radio_baud: Option<u32>,
) -> Result<(), String> {
    let mut slot = link
        .engine
        .lock()
        .map_err(|_| "The app state is locked.".to_string())?;
    if slot.is_some() {
        return Err("The link is already running.".to_string());
    }
    if radio.is_empty() || cat.is_empty() || key.is_empty() {
        return Err("Choose a port for Radio, CAT app and CW key.".to_string());
    }
    if radio == cat || radio == key || cat == key {
        return Err("The three ports must be different.".to_string());
    }

    let baud = radio_baud.unwrap_or(115200);
    if !(300..=921_600).contains(&baud) {
        return Err(format!("{} is not a valid speed.", baud));
    }

    serial::save_settings(
        &[Some(radio.clone()), Some(cat.clone()), Some(key.clone())],
        baud,
    );
    let icon_app = app.clone();
    let key_icon_cb: serial::KeyFn = Arc::new(move |down: bool| key_icon(&icon_app, down));
    match serial::start(&radio, &cat, &key, baud, link.log.clone(), Some(key_icon_cb)) {
        Ok(engine) => {
            *slot = Some(engine);
            emit_state(true);
            Ok(())
        }
        Err(e) => {
            emit_state(false);
            Err(e)
        }
    }
}

#[tauri::command]
fn stop(app: AppHandle, link: tauri::State<Link>) -> Result<(), String> {
    let mut slot = link
        .engine
        .lock()
        .map_err(|_| "The app state is locked.".to_string())?;
    if let Some(mut engine) = slot.take() {
        engine.stop_now();
        key_icon(&app, false);
        (link.log)(format!(
            "[{}] Link stopped, key lines released",
            serial::timestamp()
        ));
    }
    emit_state(false);
    Ok(())
}

/// Blue tray icon when the key is up, red when it is down.
fn key_icon(app: &AppHandle, down: bool) {
    if KEY_DOWN.swap(down, Ordering::SeqCst) == down {
        return;
    }
    let app = app.clone();
    let _ = app.clone().run_on_main_thread(move || {
        if let Some(tray) = app.tray_by_id("main") {
            let _ = tray.set_icon(Some(Image::new_owned(serial::make_cw_rgba(32, down), 32, 32)));
        }
    });
}

/// Close the ports, remove the tray icon, then end the program.
fn shutdown(app: &AppHandle) {
    trace("shutdown asked");
    if let Some(link) = app.try_state::<Link>() {
        if let Ok(mut slot) = link.engine.lock() {
            if let Some(mut engine) = slot.take() {
                engine.stop_now();
            }
        }
    }
    let _ = app.remove_tray_by_id("main");
    app.exit(0);
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    let file = SubmenuBuilder::new(app, "File")
        .text("about", "About CW Inject")
        .separator()
        .text("exit", "Exit")
        .build()?;
    let menu = MenuBuilder::new(app).item(&file).build()?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| match event.id.as_ref() {
        "about" => {
            if let Ok(mut slot) = MENU_ACTION.lock() {
                *slot = Some("about".to_string());
            }
            show_window(app);
        }
        "exit" => shutdown(app),
        _ => {}
    });
    Ok(())
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "tray-show", "Show", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "tray-exit", "Exit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &exit])?;

    TrayIconBuilder::with_id("main")
        .icon(Image::new_owned(serial::make_cw_rgba(32, false), 32, 32))
        .tooltip("CW Inject by W1VE")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray-show" => show_window(app),
            "tray-exit" => shutdown(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn main() {
    trace("main start");
    // One copy only. A second start shows the window of the first and exits.
    if !serial::take_single_instance("CW-Inject-by-W1VE") {
        trace("second copy: show the first window and exit");
        if !serial::restore_window("CW Inject by W1VE") {
            trace("first copy has no window to show");
        }
        return;
    }

    let result = tauri::Builder::default()
        .manage({
            let buf = Arc::new(Mutex::new(LogBuf {
                base: 0,
                lines: VecDeque::new(),
            }));
            let sink_buf = buf.clone();
            Link {
                engine: Mutex::new(None),
                log: Arc::new(move |text: String| {
                    if let Ok(mut b) = sink_buf.lock() {
                        b.push(text.clone());
                    }
                    emit_log(text);
                }),
                buf,
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_ports,
            saved_ports,
            saved_baud,
            log_since,
            key_state,
            take_menu_action,
            app_version,
            open_url,
            js_report,
            is_running,
            start,
            stop
        ])
        .setup(|app| {
            trace("setup start");
            let handle = app.handle().clone();
            let _ = APP.set(handle.clone());
            build_tray(&handle)?;
            build_menu(&handle)?;
            match app.get_webview_window("main") {
                Some(window) => {
                    trace("main window found");
                    let _ = window.set_icon(Image::new_owned(serial::make_cw_rgba(64, false), 64, 64));
                    let _ = window.show();
                }
                None => trace("main window MISSING"),
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Close hides to the tray; Exit in the tray menu quits.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!());
    match result {
        Ok(()) => trace("event loop ended"),
        Err(e) => trace(&format!("event loop error: {}", e)),
    }
}
