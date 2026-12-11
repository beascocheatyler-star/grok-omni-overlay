//! Grok Omni — press Cmd+G (or Ctrl+G) anywhere and grok.com appears.
//!
//! mode = "window":  floating, always-on-top, resizable window that loads grok.com
//!                   with a persistent WKWebView cookie store (your SuperGrok login sticks).
//! mode = "browser": the hotkey focuses an existing grok.com tab (Chrome/Safari/Brave/Edge)
//!                   or opens one in your default browser.
//!
//! Docs: https://v2.tauri.app/plugin/global-shortcut/
//!       https://v2.tauri.app/plugin/window-state/
//!       https://v2.tauri.app/plugin/autostart/
//!       https://v2.tauri.app/learn/system-tray/
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use omni_core::config::{Config, Mode};
use omni_core::{Token, TokenKind, Vault};
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_window_state::{AppHandleExt, StateFlags, WindowExt};

const MAIN: &str = "main";
/// Safari UA so sign-in providers treat the embedded WKWebView like Safari.
const SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";
/// Hosts whose popups stay inside the app (Grok + its sign-in providers).
/// Other new-window links open in your normal browser.
const INLINE_HOSTS: &[&str] = &[
    "grok.com", "x.ai", "x.com", "twitter.com", "accounts.google.com", "google.com",
    "gstatic.com", "appleid.apple.com", "apple.com", "challenges.cloudflare.com", "stripe.com",
];

struct AppState {
    cfg: Mutex<Config>,
    mode_window: Mutex<Option<CheckMenuItem<Wry>>>,
    mode_browser: Mutex<Option<CheckMenuItem<Wry>>>,
}

fn main() {
    let cfg = Config::load_or_default();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // launching the app again just shows Grok
            trigger(app);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        trigger(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--hidden"])))
        .manage(AppState { cfg: Mutex::new(cfg.clone()), mode_window: Mutex::new(None), mode_browser: Mutex::new(None) })
        .invoke_handler(tauri::generate_handler![list_tokens, save_token, delete_token])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            if cfg.hide_dock_icon {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            build_tray(app.handle())?;
            register_hotkeys(app.handle(), &cfg);
            sync_autostart(app.handle(), cfg.autostart);
            // Create (hidden) so grok.com is warm and instant on first Cmd+G.
            let w = create_main_window(app.handle(), &cfg)?;
            let launched_hidden = std::env::args().any(|a| a == "--hidden");
            if cfg.mode == Mode::Window && !launched_hidden {
                show(&w);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Grok Omni")
        .run(|_app, event| {
            // Keep running in the menu bar when every window is hidden/closed.
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}

// ───────────────────────────── hotkey action ─────────────────────────────

fn trigger(app: &AppHandle) {
    let cfg = app.state::<AppState>().cfg.lock().unwrap().clone();
    match cfg.mode {
        Mode::Window => toggle_main(app, &cfg),
        Mode::Browser => open_in_browser(&cfg),
    }
}

fn toggle_main(app: &AppHandle, cfg: &Config) {
    let w = match app.get_webview_window(MAIN) {
        Some(w) => w,
        None => match create_main_window(app, cfg) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("grok-omni: cannot create window: {e}");
                return;
            }
        },
    };
    let visible = w.is_visible().unwrap_or(false);
    let focused = w.is_focused().unwrap_or(false);
    if visible && focused {
        hide(app, &w);
    } else {
        show(&w);
    }
}

fn show(w: &WebviewWindow) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

fn hide(app: &AppHandle, w: &WebviewWindow) {
    let _ = app.save_window_state(StateFlags::all());
    let _ = w.hide();
    #[cfg(target_os = "macos")]
    {
        // give focus back to the app you were using
        let _ = app.hide();
    }
}

fn create_main_window(app: &AppHandle, cfg: &Config) -> tauri::Result<WebviewWindow> {
    if let Some(w) = app.get_webview_window(MAIN) {
        return Ok(w);
    }
    let url: tauri::Url = cfg.url.parse().unwrap_or_else(|_| "https://grok.com".parse().unwrap());
    let opener_cfg = cfg.clone();
    #[allow(unused_mut)]
    let mut b = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::External(url))
        .title("Grok")
        .inner_size(cfg.width, cfg.height)
        .min_inner_size(340.0, 320.0)
        .resizable(true)
        .always_on_top(cfg.always_on_top)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .center()
        .user_agent(SAFARI_UA)
        // Links that open a new window (citations, target=_blank, window.open):
        // sign-in popups stay in the app, everything else opens in your normal browser.
        .on_new_window(move |u, _features| {
            let host = u.host_str().unwrap_or("");
            let inline = INLINE_HOSTS.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
            if inline || !matches!(u.scheme(), "http" | "https") {
                NewWindowResponse::Allow
            } else {
                open_url(&opener_cfg, u.as_str());
                NewWindowResponse::Deny
            }
        });
    match cfg.window_style.as_str() {
        "frameless" => {
            b = b.decorations(false).shadow(true);
        }
        _ => {
            #[cfg(target_os = "macos")]
            {
                b = b.title_bar_style(tauri::TitleBarStyle::Transparent).hidden_title(true);
            }
        }
    }
    let w = b.build()?;
    let _ = w.restore_state(StateFlags::all());

    let app2 = app.clone();
    let hide_on_blur = cfg.hide_on_blur;
    w.on_window_event(move |e| match e {
        WindowEvent::CloseRequested { api, .. } => {
            // Close button just hides; Quit lives in the menu bar.
            api.prevent_close();
            if let Some(w) = app2.get_webview_window(MAIN) {
                hide(&app2, &w);
            }
        }
        WindowEvent::Focused(false) if hide_on_blur => {
            if let Some(w) = app2.get_webview_window(MAIN) {
                let _ = app2.save_window_state(StateFlags::all());
                let _ = w.hide();
            }
        }
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            let _ = app2.save_window_state(StateFlags::all());
        }
        _ => {}
    });
    Ok(w)
}

// ───────────────────────────── browser mode ─────────────────────────────

fn open_in_browser(cfg: &Config) {
    let host = url::Url::parse(&cfg.url)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_else(|| "grok.com".into());
    let b = cfg.browser.as_str();
    let chromium = ["Google Chrome", "Brave Browser", "Microsoft Edge", "Chromium", "Vivaldi"];
    let script = if chromium.contains(&b) {
        Some(format!(
            r#"tell application "{b}"
  activate
  set found to false
  repeat with w in windows
    set i to 0
    repeat with t in tabs of w
      set i to i + 1
      if URL of t contains "{host}" then
        set active tab index of w to i
        set index of w to 1
        set found to true
        exit repeat
      end if
    end repeat
    if found then exit repeat
  end repeat
  if not found then open location "{url}"
end tell"#,
            url = cfg.url
        ))
    } else if b == "Safari" {
        Some(format!(
            r#"tell application "Safari"
  activate
  set found to false
  repeat with w in windows
    repeat with t in tabs of w
      if URL of t contains "{host}" then
        set current tab of w to t
        set index of w to 1
        set found to true
        exit repeat
      end if
    end repeat
    if found then exit repeat
  end repeat
  if not found then open location "{url}"
end tell"#,
            url = cfg.url
        ))
    } else {
        None
    };
    if let Some(s) = script {
        let ok = std::process::Command::new("osascript")
            .arg("-e")
            .arg(s)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return;
        }
    }
    open_url(cfg, &cfg.url);
}

fn open_url(cfg: &Config, url: &str) {
    #[cfg(target_os = "macos")]
    {
        let mut c = std::process::Command::new("open");
        if cfg.browser != "default" && !cfg.browser.is_empty() {
            c.arg("-a").arg(&cfg.browser);
        }
        let _ = c.arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = cfg;
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(windows)]
    {
        let _ = cfg;
        let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
}

// ───────────────────────────── hotkeys / config ─────────────────────────────

/// Accepts "Cmd+G", "Command+G", "Ctrl+G", "Option+Space", "CmdOrCtrl+Shift+G" ...
fn normalize_hotkey(s: &str) -> String {
    s.split('+')
        .map(|p| match p.trim().to_ascii_lowercase().as_str() {
            "cmd" | "command" | "⌘" | "meta" | "super" => "Super".to_string(),
            "ctrl" | "control" | "⌃" => "Control".to_string(),
            "opt" | "option" | "alt" | "⌥" => "Alt".to_string(),
            "shift" | "⇧" => "Shift".to_string(),
            "cmdorctrl" | "commandorcontrol" => "CommandOrControl".to_string(),
            k if k.len() == 1 => k.to_ascii_uppercase(),
            _ => p.trim().to_string(),
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn register_hotkeys(app: &AppHandle, cfg: &Config) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    for h in &cfg.hotkeys {
        let norm = normalize_hotkey(h);
        match norm.parse::<Shortcut>() {
            Ok(sc) => {
                if let Err(e) = gs.register(sc) {
                    eprintln!("grok-omni: could not register hotkey {h}: {e}");
                }
            }
            Err(e) => eprintln!("grok-omni: bad hotkey '{h}': {e}"),
        }
    }
}

fn sync_autostart(app: &AppHandle, on: bool) {
    let al = app.autolaunch();
    let is = al.is_enabled().unwrap_or(false);
    if on && !is {
        let _ = al.enable();
    } else if !on && is {
        let _ = al.disable();
    }
}

fn reload_config(app: &AppHandle) {
    let new = Config::load_or_default();
    register_hotkeys(app, &new);
    sync_autostart(app, new.autostart);
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.set_always_on_top(new.always_on_top);
    }
    set_mode_checks(app, new.mode);
    *app.state::<AppState>().cfg.lock().unwrap() = new;
}

fn set_mode(app: &AppHandle, mode: Mode) {
    let v = match mode {
        Mode::Window => "\"window\"",
        Mode::Browser => "\"browser\"",
    };
    if let Err(e) = Config::set_key("mode", v) {
        eprintln!("grok-omni: could not save mode: {e}");
    }
    app.state::<AppState>().cfg.lock().unwrap().mode = mode;
    set_mode_checks(app, mode);
}

fn set_mode_checks(app: &AppHandle, mode: Mode) {
    let st = app.state::<AppState>();
    let mw = st.mode_window.lock().unwrap().clone();
    let mb = st.mode_browser.lock().unwrap().clone();
    if let Some(m) = mw {
        let _ = m.set_checked(mode == Mode::Window);
    }
    if let Some(m) = mb {
        let _ = m.set_checked(mode == Mode::Browser);
    }
}

// ───────────────────────────── tray / menu bar ─────────────────────────────

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let cfg = app.state::<AppState>().cfg.lock().unwrap().clone();
    let keys = cfg.hotkeys.join(" / ");
    let toggle = MenuItem::with_id(app, "toggle", format!("Show / Hide Grok   ({keys})"), true, None::<&str>)?;
    let browser = MenuItem::with_id(app, "browser", "Open Grok in Browser", true, None::<&str>)?;
    let mw = CheckMenuItem::with_id(app, "mode_window", "Hotkey → Floating Window", true, cfg.mode == Mode::Window, None::<&str>)?;
    let mb = CheckMenuItem::with_id(app, "mode_browser", "Hotkey → Browser Tab", true, cfg.mode == Mode::Browser, None::<&str>)?;
    let pin = CheckMenuItem::with_id(app, "pin", "Always on Top", true, cfg.always_on_top, None::<&str>)?;
    let login = CheckMenuItem::with_id(app, "autostart", "Launch at Login", true, cfg.autostart, None::<&str>)?;
    let tokens = MenuItem::with_id(app, "tokens", "Tokens (Keychain)…", true, None::<&str>)?;
    let reload_page = MenuItem::with_id(app, "reload_page", "Reload grok.com", true, None::<&str>)?;
    let edit = MenuItem::with_id(app, "edit_config", "Edit Config…", true, None::<&str>)?;
    let reload = MenuItem::with_id(app, "reload_config", "Reload Config", true, None::<&str>)?;
    let agent_dir = MenuItem::with_id(app, "agent_dir", "Open Agent Output (~/OmniAgent)", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Grok Omni", true, Some("CmdOrCtrl+Q"))?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[&toggle, &browser, &sep()?, &mw, &mb, &pin, &login, &sep()?, &tokens, &reload_page, &edit, &reload, &agent_dir, &sep()?, &quit],
    )?;
    {
        let st = app.state::<AppState>();
        *st.mode_window.lock().unwrap() = Some(mw.clone());
        *st.mode_browser.lock().unwrap() = Some(mb.clone());
    }

    let pin2 = pin.clone();
    let login2 = login.clone();
    let mut tray = TrayIconBuilder::with_id("omni")
        .tooltip("Grok Omni")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, ev| match ev.id().as_ref() {
            "toggle" => {
                let cfg = app.state::<AppState>().cfg.lock().unwrap().clone();
                toggle_main(app, &cfg);
            }
            "browser" => {
                let cfg = app.state::<AppState>().cfg.lock().unwrap().clone();
                open_in_browser(&cfg);
            }
            "mode_window" => set_mode(app, Mode::Window),
            "mode_browser" => set_mode(app, Mode::Browser),
            "pin" => {
                let on = pin2.is_checked().unwrap_or(true);
                let _ = Config::set_key("always_on_top", if on { "true" } else { "false" });
                app.state::<AppState>().cfg.lock().unwrap().always_on_top = on;
                if let Some(w) = app.get_webview_window(MAIN) {
                    let _ = w.set_always_on_top(on);
                }
            }
            "autostart" => {
                let on = login2.is_checked().unwrap_or(false);
                let _ = Config::set_key("autostart", if on { "true" } else { "false" });
                app.state::<AppState>().cfg.lock().unwrap().autostart = on;
                sync_autostart(app, on);
            }
            "tokens" => open_tokens_window(app),
            "reload_page" => {
                if let Some(w) = app.get_webview_window(MAIN) {
                    let _ = w.eval("location.reload()");
                }
            }
            "edit_config" => {
                let p = Config::path();
                if !p.exists() {
                    let _ = Config::load();
                }
                #[cfg(target_os = "macos")]
                let _ = std::process::Command::new("open").arg("-t").arg(&p).spawn();
                #[cfg(not(target_os = "macos"))]
                let _ = std::process::Command::new("xdg-open").arg(&p).spawn();
            }
            "reload_config" => reload_config(app),
            "agent_dir" => {
                if let Some(h) = std::env::var_os("HOME") {
                    let d = std::path::PathBuf::from(h).join("OmniAgent");
                    let _ = std::fs::create_dir_all(&d);
                    let cfg = Config { browser: "default".into(), ..Config::default() };
                    open_url(&cfg, &d.to_string_lossy());
                }
            }
            "quit" => {
                let _ = app.save_window_state(StateFlags::all());
                app.exit(0);
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn open_tokens_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("tokens") {
        show(&w);
        return;
    }
    match WebviewWindowBuilder::new(app, "tokens", WebviewUrl::App("tokens.html".into()))
        .title("Grok Omni · Tokens")
        .inner_size(560.0, 620.0)
        .resizable(true)
        .always_on_top(true)
        .center()
        .build()
    {
        Ok(w) => show(&w),
        Err(e) => eprintln!("grok-omni: tokens window: {e}"),
    }
}

// ───────────────────────────── vault commands (Tokens window only) ─────────────────────────────

#[tauri::command]
fn list_tokens() -> Result<Vec<omni_core::vault::TokenInfo>, String> {
    Vault::list().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_token(
    name: String,
    kind: String,
    value: String,
    base_url: Option<String>,
    header: Option<String>,
    note: Option<String>,
) -> Result<(), String> {
    let kind: TokenKind = kind.parse().map_err(|e: anyhow::Error| e.to_string())?;
    let clean = |o: Option<String>| o.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    Vault::set(&Token { name: name.trim().to_string(), kind, value: value.trim().to_string(), base_url: clean(base_url), header: clean(header), note: clean(note) })
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_token(name: String) -> Result<bool, String> {
    Vault::delete(&name).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotkeys_parse() {
        for h in ["Cmd+G", "Ctrl+G", "Command+Shift+G", "Option+Space", "CmdOrCtrl+G"] {
            let n = normalize_hotkey(h);
            assert!(n.parse::<Shortcut>().is_ok(), "{h} -> {n}");
        }
    }
}
