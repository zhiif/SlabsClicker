#![windows_subsystem = "windows"]

mod clicker;
mod config;
mod overlay;

use clicker::{get_cursor_pos, ClickerEngine};
use config::{load_config, save_config, AppConfig, ClickPoint};
use overlay::OverlayManager;
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON,
};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use wry::WebViewBuilder;

#[derive(Debug, Clone)]
enum UserEvent {
    Ipc(String),
    RunStateChanged(bool),
    MarkerMoved(u32, i32, i32),
    PickedPosition(String, i32, i32),
    CapturedHotkey(u32, String),
    UpdateResult(String),
    UpdateFailed(String),
    TickStats,
    TrayMenu(String),
}

#[derive(Deserialize)]
#[serde(tag = "cmd")]
enum IpcMsg {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "win_min")]
    WinMin,
    #[serde(rename = "win_hide")]
    WinHide,
    #[serde(rename = "win_drag")]
    WinDrag,
    #[serde(rename = "save_config")]
    SaveConfig { config: AppConfig },
    #[serde(rename = "toggle_run")]
    ToggleRun,
    #[serde(rename = "pick_pos")]
    PickPos { target: String },
    #[serde(rename = "capture_hotkey")]
    CaptureHotkey,
    #[serde(rename = "reset_clicks")]
    ResetClicks,
    #[serde(rename = "restart_as_admin")]
    RestartAsAdmin,
    #[serde(rename = "open_url")]
    OpenUrl { url: String },
    #[serde(rename = "check_update")]
    CheckUpdate,
    #[serde(rename = "download_update")]
    DownloadUpdate { url: String },
    #[serde(rename = "quit")]
    Quit,
}

const APP_VERSION: &str = "1.0.1";
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn parse_ver_tuple(v: &str) -> Vec<u32> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|s| s.parse::<u32>().unwrap_or(0))
        .collect()
}

fn is_newer_version(remote: &str, local: &str) -> bool {
    let r = parse_ver_tuple(remote);
    let l = parse_ver_tuple(local);
    let len = r.len().max(l.len());
    for i in 0..len {
        let rv = *r.get(i).unwrap_or(&0);
        let lv = *l.get(i).unwrap_or(&0);
        if rv > lv {
            return true;
        }
        if rv < lv {
            return false;
        }
    }
    false
}

#[derive(Serialize)]
struct UiStatePayload {
    config: AppConfig,
    running: bool,
    total_clicks: u64,
    cursor_x: i32,
    cursor_y: i32,
    is_admin: bool,
}

fn create_app_icon_rgba() -> (Vec<u8>, u32, u32) {
    (include_bytes!("../assets/logo_32.rgba").to_vec(), 32, 32)
}

fn create_tray_icon_rgba() -> Icon {
    let (rgba, w, h) = create_app_icon_rgba();
    Icon::from_rgba(rgba, w, h).expect("valid tray icon")
}

fn vk_to_label(vk: u32) -> String {
    match vk {
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x24 => "Home".to_string(),
        0x23 => "End".to_string(),
        0x21 => "PgUp".to_string(),
        0x22 => "PgDn".to_string(),
        0x20 => "Space".to_string(),
        0x09 => "Tab".to_string(),
        0xC0 => "`".to_string(),
        0x30..=0x39 => format!("{}", (vk as u8) as char),
        0x41..=0x5A => format!("{}", (vk as u8) as char),
        _ => format!("VK_{:02X}", vk),
    }
}

fn is_running_as_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn restart_as_admin(start_in_tray: bool) {
    if let Ok(exe) = std::env::current_exe() {
        let exe_w = to_wide_null(&exe.to_string_lossy());
        let args_w = to_wide_null(if start_in_tray { "--tray" } else { "" });
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("runas"),
                PCWSTR(exe_w.as_ptr()),
                PCWSTR(args_w.as_ptr()),
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

fn sync_autostart(enable: bool) {
    let mut hkey = HKEY::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_res.is_ok() {
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let val = format!("\"{}\" --tray", exe.to_string_lossy());
                let val_w = to_wide_null(&val);
                let bytes = unsafe {
                    std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2)
                };
                unsafe {
                    let _ = RegSetValueExW(hkey, w!("MultiClicker"), 0, REG_SZ, Some(bytes));
                }
            }
        } else {
            unsafe {
                let _ = RegDeleteValueW(hkey, w!("MultiClicker"));
            }
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
}

fn main() {
    let start_in_tray = std::env::args().any(|a| a == "--tray");
    let initial_cfg = load_config();
    if initial_cfg.run_as_admin && !is_running_as_admin() {
        restart_as_admin(start_in_tray);
        return;
    }

    let config = Arc::new(Mutex::new(initial_cfg));
    let engine = ClickerEngine::new(config.clone());
    let capturing_hotkey = Arc::new(AtomicBool::new(false));
    let picking_pos = Arc::new(AtomicBool::new(false));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();

    let (icon_rgba, icon_w, icon_h) = create_app_icon_rgba();
    let win_icon = tao::window::Icon::from_rgba(icon_rgba, icon_w, icon_h).ok();

    let window = WindowBuilder::new()
        .with_title("Multi Clicker")
        .with_inner_size(LogicalSize::new(904.0, 522.0))
        .with_decorations(false)
        .with_resizable(false)
        .with_visible(!start_in_tray)
        .with_window_icon(win_icon)
        .build(&event_loop)
        .expect("Failed to create window");

    let html = include_str!("../ui/index.html");
    let proxy_ipc = proxy.clone();
    let webview = WebViewBuilder::new()
        .with_custom_protocol("app".into(), |_id, req| {
            let path = req.uri().path();
            let (bytes, mime): (&'static [u8], &str) = match path {
                "/logo.png" => (include_bytes!("../assets/logo.png"), "image/png"),
                "/silentialabs.png" => (include_bytes!("../assets/silentialabs.png"), "image/png"),
                "/creator.gif" => (include_bytes!("../assets/creator.gif"), "image/gif"),
                _ => (b"", "application/octet-stream"),
            };
            let status = if bytes.is_empty() { 404 } else { 200 };
            wry::http::Response::builder()
                .status(status)
                .header("Content-Type", mime)
                .header("Access-Control-Allow-Origin", "*")
                .body(std::borrow::Cow::Borrowed(bytes))
                .unwrap()
        })
        .with_html(html)
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&window)
        .expect("Failed to build WebView2");

    // System Tray
    let tray_menu = Menu::new();
    let item_show = MenuItem::with_id("show", "Buka", true, None);
    let item_toggle = MenuItem::with_id("toggle", "Start / Stop", true, None);
    let item_about = MenuItem::with_id("about", "Tentang", true, None);
    let item_sep = PredefinedMenuItem::separator();
    let item_quit = MenuItem::with_id("quit", "Keluar", true, None);
    let _ = tray_menu.append_items(&[&item_show, &item_toggle, &item_about, &item_sep, &item_quit]);

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("Multi Clicker — Siap")
        .with_icon(create_tray_icon_rgba())
        .build()
        .ok();

    let proxy_tray = proxy.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = proxy_tray.send_event(UserEvent::TrayMenu(event.id.0));
    }));

    // Global Hotkey Watcher Thread
    {
        let cfg_hk = config.clone();
        let eng_hk = engine.clone();
        let cap_hk = capturing_hotkey.clone();
        let pick_hk = picking_pos.clone();
        let proxy_hk = proxy.clone();

        thread::spawn(move || {
            let mut was_down = false;
            loop {
                thread::sleep(Duration::from_millis(20));
                if cap_hk.load(Ordering::SeqCst) || pick_hk.load(Ordering::SeqCst) {
                    was_down = false;
                    continue;
                }
                let (vk, mode) = {
                    let c = cfg_hk.lock().unwrap();
                    (c.hotkey_vk as i32, c.trigger_mode.clone())
                };
                let is_down = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };

                if mode == "hold" {
                    if is_down && !was_down {
                        let p = proxy_hk.clone();
                        eng_hk.start(Arc::new(move |r| {
                            let _ = p.send_event(UserEvent::RunStateChanged(r));
                        }));
                    } else if !is_down && was_down {
                        let p = proxy_hk.clone();
                        eng_hk.stop(Arc::new(move |r| {
                            let _ = p.send_event(UserEvent::RunStateChanged(r));
                        }));
                    }
                } else if is_down && !was_down {
                    let p = proxy_hk.clone();
                    eng_hk.toggle(Arc::new(move |r| {
                        let _ = p.send_event(UserEvent::RunStateChanged(r));
                    }));
                }
                was_down = is_down;
            }
        });
    }

    // Periodic UI stats ticker (cursor coords + click count)
    {
        let proxy_tick = proxy.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(250));
            let _ = proxy_tick.send_event(UserEvent::TickStats);
        });
    }

    let mut overlay = OverlayManager::new();

    let is_admin = is_running_as_admin();
    let push_state = move |wv: &wry::WebView, cfg: &Arc<Mutex<AppConfig>>, eng: &ClickerEngine| {
        let (cx, cy) = get_cursor_pos();
        let payload = UiStatePayload {
            config: cfg.lock().unwrap().clone(),
            running: eng.is_running(),
            total_clicks: eng.total_clicks.load(Ordering::Relaxed),
            cursor_x: cx,
            cursor_y: cy,
            is_admin,
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            let _ = wv.evaluate_script(&format!("window.__onRustState && window.__onRustState({});", json));
        }
    };

    let sync_overlay = |ov: &mut OverlayManager, cfg: &Arc<Mutex<AppConfig>>, eng: &ClickerEngine, proxy_mv: &EventLoopProxy<UserEvent>| {
        let c = cfg.lock().unwrap().clone();
        let show = c.mode == "multi" && c.multi.show_markers;
        let running = eng.is_running();
        let p = proxy_mv.clone();
        ov.sync_markers(
            show,
            running,
            &c.multi.points,
            Arc::new(move |id, x, y| {
                let _ = p.send_event(UserEvent::MarkerMoved(id, x, y));
            }),
        );
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                window.set_visible(false);
            }
            Event::UserEvent(ue) => match ue {
                UserEvent::Ipc(body) => {
                    if let Ok(msg) = serde_json::from_str::<IpcMsg>(&body) {
                        match msg {
                            IpcMsg::Ready => {
                                push_state(&webview, &config, &engine);
                                sync_overlay(&mut overlay, &config, &engine, &proxy);
                            }
                            IpcMsg::WinMin => {
                                window.set_minimized(true);
                            }
                            IpcMsg::WinHide => {
                                window.set_visible(false);
                            }
                            IpcMsg::WinDrag => {
                                let _ = window.drag_window();
                            }
                            IpcMsg::SaveConfig { config: new_cfg } => {
                                let autostart_changed = {
                                    let mut guard = config.lock().unwrap();
                                    let changed = guard.autostart != new_cfg.autostart;
                                    *guard = new_cfg.clone();
                                    save_config(&guard);
                                    changed
                                };
                                if autostart_changed {
                                    sync_autostart(new_cfg.autostart);
                                }
                                sync_overlay(&mut overlay, &config, &engine, &proxy);
                            }
                            IpcMsg::ToggleRun => {
                                let p = proxy.clone();
                                engine.toggle(Arc::new(move |r| {
                                    let _ = p.send_event(UserEvent::RunStateChanged(r));
                                }));
                            }
                            IpcMsg::ResetClicks => {
                                engine.total_clicks.store(0, Ordering::Relaxed);
                                push_state(&webview, &config, &engine);
                            }
                            IpcMsg::RestartAsAdmin => {
                                overlay.clear();
                                restart_as_admin(false);
                                *control_flow = ControlFlow::Exit;
                            }
                            IpcMsg::OpenUrl { url } => {
                                if url.starts_with("https://") {
                                    let url_w = to_wide_null(&url);
                                    unsafe {
                                        let _ = ShellExecuteW(
                                            None,
                                            w!("open"),
                                            PCWSTR(url_w.as_ptr()),
                                            None,
                                            None,
                                            SW_SHOWNORMAL,
                                        );
                                    }
                                }
                            }
                            IpcMsg::PickPos { target } => {
                                if picking_pos.swap(true, Ordering::SeqCst) {
                                    return;
                                }
                                window.set_minimized(true);
                                let pick_flag = picking_pos.clone();
                                let p = proxy.clone();
                                thread::spawn(move || {
                                    // Wait for current click release
                                    while unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 } {
                                        thread::sleep(Duration::from_millis(15));
                                    }
                                    loop {
                                        thread::sleep(Duration::from_millis(15));
                                        if unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 } {
                                            pick_flag.store(false, Ordering::SeqCst);
                                            let _ = p.send_event(UserEvent::PickedPosition("cancel".into(), 0, 0));
                                            break;
                                        }
                                        if unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 } {
                                            let (x, y) = get_cursor_pos();
                                            pick_flag.store(false, Ordering::SeqCst);
                                            let _ = p.send_event(UserEvent::PickedPosition(target, x, y));
                                            break;
                                        }
                                    }
                                });
                            }
                            IpcMsg::CaptureHotkey => {
                                if capturing_hotkey.swap(true, Ordering::SeqCst) {
                                    return;
                                }
                                let cap_flag = capturing_hotkey.clone();
                                let p = proxy.clone();
                                thread::spawn(move || {
                                    let candidates: Vec<u32> = (0x70..=0x7B)
                                        .chain(0x41..=0x5A)
                                        .chain(0x30..=0x39)
                                        .chain([0x2D, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x20, 0x09, 0xC0])
                                        .collect();
                                    thread::sleep(Duration::from_millis(180));
                                    'outer: loop {
                                        thread::sleep(Duration::from_millis(15));
                                        if unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 } {
                                            cap_flag.store(false, Ordering::SeqCst);
                                            let _ = p.send_event(UserEvent::CapturedHotkey(0, String::new()));
                                            break;
                                        }
                                        for &vk in &candidates {
                                            if unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 } {
                                                cap_flag.store(false, Ordering::SeqCst);
                                                let _ = p.send_event(UserEvent::CapturedHotkey(vk, vk_to_label(vk)));
                                                break 'outer;
                                            }
                                        }
                                    }
                                });
                            }
                            IpcMsg::CheckUpdate => {
                                let p = proxy.clone();
                                thread::spawn(move || {
                                    let out = Command::new("curl.exe")
                                        .args([
                                            "-fsSL",
                                            "--max-time",
                                            "8",
                                            "https://silentialabs.my.id/software/MultiClicker/version.json",
                                        ])
                                        .creation_flags(CREATE_NO_WINDOW)
                                        .output();
                                    match out {
                                        Ok(res) if res.status.success() => {
                                            let body = String::from_utf8_lossy(&res.stdout);
                                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                                                let remote_ver = val.get("version").and_then(|v| v.as_str()).unwrap_or(APP_VERSION);
                                                let newer = is_newer_version(remote_ver, APP_VERSION);
                                                let payload = serde_json::json!({
                                                    "ok": true,
                                                    "hasUpdate": newer,
                                                    "version": remote_ver,
                                                    "current": APP_VERSION,
                                                    "url": val.get("url").and_then(|v| v.as_str()).unwrap_or("https://silentialabs.my.id/software/MultiClicker/"),
                                                    "downloadUrl": val.get("downloadUrl").and_then(|v| v.as_str()).unwrap_or(""),
                                                    "notes": val.get("notes").and_then(|v| v.as_str()).unwrap_or("")
                                                });
                                                let _ = p.send_event(UserEvent::UpdateResult(payload.to_string()));
                                            } else {
                                                let _ = p.send_event(UserEvent::UpdateResult(
                                                    serde_json::json!({"ok": false}).to_string(),
                                                ));
                                            }
                                        }
                                        _ => {
                                            let _ = p.send_event(UserEvent::UpdateResult(
                                                serde_json::json!({"ok": false}).to_string(),
                                            ));
                                        }
                                    }
                                });
                            }
                            IpcMsg::DownloadUpdate { url } => {
                                if !url.starts_with("https://") {
                                    return;
                                }
                                let p = proxy.clone();
                                thread::spawn(move || {
                                    let tmp = std::env::temp_dir().join("MultiClicker-Setup-Update.exe");
                                    let out = Command::new("curl.exe")
                                        .args(["-fsSL", "--max-time", "45", "-o"])
                                        .arg(&tmp)
                                        .arg(&url)
                                        .creation_flags(CREATE_NO_WINDOW)
                                        .output();
                                    match out {
                                        Ok(res) if res.status.success() && tmp.exists() => {
                                            let exe_w = to_wide_null(&tmp.to_string_lossy());
                                            let args_w = to_wide_null("/autoupdate");
                                            unsafe {
                                                let _ = ShellExecuteW(
                                                    None,
                                                    w!("open"),
                                                    PCWSTR(exe_w.as_ptr()),
                                                    PCWSTR(args_w.as_ptr()),
                                                    None,
                                                    SW_SHOWNORMAL,
                                                );
                                            }
                                            let _ = p.send_event(UserEvent::TrayMenu("quit".to_string()));
                                        }
                                        _ => {
                                            let _ = p.send_event(UserEvent::UpdateFailed(
                                                "Gagal mengunduh file installer update.".to_string(),
                                            ));
                                        }
                                    }
                                });
                            }
                            IpcMsg::Quit => {
                                overlay.clear();
                                *control_flow = ControlFlow::Exit;
                            }
                        }
                    }
                }
                UserEvent::RunStateChanged(running) => {
                    overlay.set_click_through(running);
                    if let Some(ref ti) = tray_icon {
                        let tip = if running {
                            "Multi Clicker — Aktif"
                        } else {
                            "Multi Clicker — Siap"
                        };
                        let _ = ti.set_tooltip(Some(tip));
                    }
                    push_state(&webview, &config, &engine);
                }
                UserEvent::MarkerMoved(id, x, y) => {
                    {
                        let mut guard = config.lock().unwrap();
                        if let Some(pt) = guard.multi.points.iter_mut().find(|p| p.id == id) {
                            pt.x = x;
                            pt.y = y;
                        }
                        save_config(&guard);
                    }
                    push_state(&webview, &config, &engine);
                }
                UserEvent::PickedPosition(target, x, y) => {
                    window.set_minimized(false);
                    window.set_focus();
                    if target == "single" {
                        let mut guard = config.lock().unwrap();
                        guard.single.pos_mode = "fixed".to_string();
                        guard.single.x = x;
                        guard.single.y = y;
                        save_config(&guard);
                    } else if target == "multi_add" {
                        let mut guard = config.lock().unwrap();
                        let next_id = guard.multi.points.iter().map(|p| p.id).max().unwrap_or(0) + 1;
                        guard.multi.points.push(ClickPoint {
                            id: next_id,
                            name: format!("Titik {}", next_id),
                            enabled: true,
                            x,
                            y,
                            button: "left".to_string(),
                            click_type: "single".to_string(),
                            delay_ms: 200,
                        });
                        guard.multi.show_markers = true;
                        save_config(&guard);
                    } else if let Some(id_str) = target.strip_prefix("multi_edit:") {
                        if let Ok(id) = id_str.parse::<u32>() {
                            let mut guard = config.lock().unwrap();
                            if let Some(pt) = guard.multi.points.iter_mut().find(|p| p.id == id) {
                                pt.x = x;
                                pt.y = y;
                            }
                            save_config(&guard);
                        }
                    }
                    sync_overlay(&mut overlay, &config, &engine, &proxy);
                    push_state(&webview, &config, &engine);
                }
                UserEvent::CapturedHotkey(vk, label) => {
                    if vk > 0 {
                        let mut guard = config.lock().unwrap();
                        guard.hotkey_vk = vk;
                        guard.hotkey_label = label;
                        save_config(&guard);
                    }
                    push_state(&webview, &config, &engine);
                }
                UserEvent::UpdateResult(json) => {
                    let _ = webview.evaluate_script(&format!(
                        "window.__onRustUpdateResult && window.__onRustUpdateResult({});",
                        json
                    ));
                }
                UserEvent::UpdateFailed(msg) => {
                    let _ = webview.evaluate_script(&format!(
                        "window.__onRustUpdateFailed && window.__onRustUpdateFailed({});",
                        serde_json::to_string(&msg).unwrap_or_else(|_| "\"Error\"".into())
                    ));
                }
                UserEvent::TickStats => {
                    let (cx, cy) = get_cursor_pos();
                    let clicks = engine.total_clicks.load(Ordering::Relaxed);
                    let running = engine.is_running();
                    let _ = webview.evaluate_script(&format!(
                        "window.__onRustTick && window.__onRustTick({{running:{},total_clicks:{},cursor_x:{},cursor_y:{}}});",
                        running, clicks, cx, cy
                    ));
                }
                UserEvent::TrayMenu(id) => match id.as_str() {
                    "show" => {
                        window.set_visible(true);
                        window.set_minimized(false);
                        window.set_focus();
                    }
                    "toggle" => {
                        let p = proxy.clone();
                        engine.toggle(Arc::new(move |r| {
                            let _ = p.send_event(UserEvent::RunStateChanged(r));
                        }));
                    }
                    "about" => {
                        window.set_visible(true);
                        window.set_minimized(false);
                        window.set_focus();
                        let _ = webview.evaluate_script("window.__onRustNav && window.__onRustNav('about');");
                    }
                    "quit" => {
                        overlay.clear();
                        *control_flow = ControlFlow::Exit;
                    }
                    _ => {}
                },
            },
            _ => {}
        }
    });
}
