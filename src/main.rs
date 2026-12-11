// CW Inject by W1VE
// A Tauri shell around the Win32 CAT relay with DTR/RTS CW key injection.

#![windows_subsystem = "windows"]

mod serial;

use std::sync::{Arc, Mutex, OnceLock};

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();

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

struct Link {
    engine: Mutex<Option<serial::Engine>>,
    log: serial::LogFn,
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
    link: tauri::State<Link>,
    radio: String,
    cat: String,
    key: String,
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

    serial::save_settings(&[Some(radio.clone()), Some(cat.clone()), Some(key.clone())]);
    match serial::start(&radio, &cat, &key, link.log.clone()) {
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
fn stop(link: tauri::State<Link>) -> Result<(), String> {
    let mut slot = link
        .engine
        .lock()
        .map_err(|_| "The app state is locked.".to_string())?;
    if let Some(mut engine) = slot.take() {
        engine.stop_now();
        (link.log)(format!(
            "[{}] Link stopped, key lines released",
            serial::timestamp()
        ));
    }
    emit_state(false);
    Ok(())
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &exit])?;

    TrayIconBuilder::with_id("main")
        .icon(Image::new_owned(serial::make_cw_rgba(32), 32, 32))
        .tooltip("CW Inject by W1VE")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_window(app),
            "exit" => app.exit(0),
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
    let result = tauri::Builder::default()
        .manage(Link {
            engine: Mutex::new(None),
            log: Arc::new(|text: String| emit_log(text)),
        })
        .invoke_handler(tauri::generate_handler![
            list_ports,
            saved_ports,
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
            match app.get_webview_window("main") {
                Some(window) => {
                    trace("main window found");
                    let _ = window.set_icon(Image::new_owned(serial::make_cw_rgba(64), 64, 64));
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
