use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::oneshot;
use url::Url;
use wry::WebViewBuilder;
use zeroize::Zeroize;

pub const LOGIN_WINDOW_ARG: &str = "--login-window";
const LOGIN_PREFILL_ARG: &str = "--prefill-stdin";
const COOKIE_PREFIX: &str = "RAM_COOKIE:";
const MAX_PREFILL_BYTES: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct LoginPrefill {
    username: String,
    password: String,
}

fn read_prefill_from_stdin() -> Option<LoginPrefill> {
    let mut buf = Vec::new();
    std::io::stdin()
        .take(MAX_PREFILL_BYTES)
        .read_to_end(&mut buf)
        .ok()?;
    let parsed = serde_json::from_slice::<LoginPrefill>(&buf).ok();
    buf.zeroize();
    parsed
}

pub fn build_login_prefill_script(username: &str, password: &str) -> String {
    let user_js = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".to_string());
    let pass_js = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(function() {{
  if (window.location.hostname !== "www.roblox.com" || !window.location.pathname.startsWith("/login")) {{
    return;
  }}
  var u = {user_js};
  var p = {pass_js};
  var setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value");
  function setNative(el, val) {{
    if (setter && setter.set) {{
      setter.set.call(el, val);
    }} else {{
      el.value = val;
    }}
    el.dispatchEvent(new Event("input", {{ bubbles: true }}));
    el.dispatchEvent(new Event("change", {{ bubbles: true }}));
  }}
  var filledUser = false;
  var filledPass = false;
  var attempts = 0;
  var timer = window.setInterval(function() {{
    attempts += 1;
    var uEl = document.getElementById("login-username") || document.querySelector('input[name="username"]');
    var pEl = document.getElementById("login-password") || document.querySelector('input[name="password"]');
    if (uEl && !filledUser) {{
      setNative(uEl, u);
      filledUser = true;
    }}
    if (pEl && !filledPass) {{
      setNative(pEl, p);
      filledPass = true;
    }}
    if ((filledUser && filledPass) || attempts >= 40) {{
      window.clearInterval(timer);
    }}
  }}, 250);
}})();"#
    )
}

pub fn run_login_window() -> Result<()> {
    let wants_prefill = std::env::args().any(|a| a == LOGIN_PREFILL_ARG);
    let mut prefill_script = if wants_prefill {
        read_prefill_from_stdin().map(|mut creds| {
            let s = build_login_prefill_script(&creds.username, &creds.password);
            creds.username.zeroize();
            creds.password.zeroize();
            s
        })
    } else {
        None
    };

    let event_loop = EventLoop::new();
    #[cfg(target_os = "macos")]
    install_macos_edit_menu();

    let window = WindowBuilder::new()
        .with_title("Roblox Login — RoMac")
        .with_inner_size(LogicalSize::new(520.0, 720.0))
        .build(&event_loop)
        .context("Failed to create login window")?;

    let mut builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_navigation_handler(|raw_url| {
            Url::parse(&raw_url)
                .map(|u| u.scheme() == "https")
                .unwrap_or(false)
        })
        .with_url("https://www.roblox.com/login");

    if let Some(script) = prefill_script.as_deref() {
        builder = builder.with_initialization_script(script);
    }

    let webview = builder
        .build(&window)
        .context("Failed to create webview login session")?;

    if let Some(mut s) = prefill_script.take() {
        s.zeroize();
    }

    let mut next_poll = Instant::now() + Duration::from_millis(500);
    let mut emitted = false;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(next_poll);

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::MainEventsCleared => {
                let now = Instant::now();
                if now >= next_poll && !emitted {
                    next_poll = now + Duration::from_millis(500);
                    if let Some(cookie_val) = poll_roblosecurity(&webview) {
                        emitted = true;
                        println!("{COOKIE_PREFIX}{cookie_val}");
                        let _ = std::io::stdout().flush();
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            _ => {}
        }
    });
}

fn is_roblox_cookie_domain(domain: Option<&str>) -> bool {
    let Some(raw) = domain else {
        return false;
    };
    let host = raw.trim().trim_start_matches('.').to_ascii_lowercase();
    host == "roblox.com" || host.ends_with(".roblox.com")
}

fn poll_roblosecurity(webview: &wry::WebView) -> Option<String> {
    if let Ok(cookies) = webview.cookies_for_url("https://www.roblox.com") {
        for c in cookies {
            if c.name() == ".ROBLOSECURITY"
                && !c.value().trim().is_empty()
                && c.secure() == Some(true)
                && is_roblox_cookie_domain(c.domain())
            {
                return Some(c.value().to_string());
            }
        }
    }
    if let Ok(cookies) = webview.cookies() {
        for c in cookies {
            if c.name() == ".ROBLOSECURITY"
                && !c.value().trim().is_empty()
                && c.secure() == Some(true)
                && is_roblox_cookie_domain(c.domain())
            {
                return Some(c.value().to_string());
            }
        }
    }
    None
}

pub async fn spawn_login_window_async(
    prefill: Option<(String, String)>,
    mut cancel_rx: Option<oneshot::Receiver<()>>,
) -> Result<Option<String>> {
    let exe = std::env::current_exe().context("Failed to resolve current executable path")?;
    let mut cmd = Command::new(exe);
    cmd.arg(LOGIN_WINDOW_ARG)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if prefill.is_some() {
        cmd.arg(LOGIN_PREFILL_ARG).stdin(std::process::Stdio::piped());
    }
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd
        .spawn()
        .context("Failed to launch browser login window")?;

    if let Some((mut username, mut password)) = prefill {
        let mut payload = serde_json::to_vec(&LoginPrefill {
            username: std::mem::take(&mut username),
            password: std::mem::take(&mut password),
        })?;
        username.zeroize();
        password.zeroize();
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&payload).await;
            let _ = stdin.flush().await;
            drop(stdin);
        }
        payload.zeroize();
    }

    let stdout = child
        .stdout
        .take()
        .context("Failed to capture login window stdout")?;
    let mut reader = BufReader::new(stdout).lines();

    let mut captured = None;
    let mut cancelled = false;
    loop {
        if let Some(rx) = cancel_rx.as_mut() {
            tokio::select! {
                _ = rx => {
                    cancelled = true;
                    break;
                }
                line_res = reader.next_line() => {
                    match line_res {
                        Ok(Some(line)) => {
                            if let Some(rest) = line.strip_prefix(COOKIE_PREFIX) {
                                let trimmed = rest.trim();
                                if !trimmed.is_empty() {
                                    captured = Some(trimmed.to_string());
                                    break;
                                }
                            }
                        }
                        _ => break,
                    }
                }
            }
        } else {
            match reader.next_line().await {
                Ok(Some(line)) => {
                    if let Some(rest) = line.strip_prefix(COOKIE_PREFIX) {
                        let trimmed = rest.trim();
                        if !trimmed.is_empty() {
                            captured = Some(trimmed.to_string());
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    if cancelled {
        let _ = child.kill().await;
    }
    let _ = child.wait().await;
    Ok(captured)
}

#[cfg(target_os = "macos")]
fn install_macos_edit_menu() {
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };

    let main_menu = NSMenu::new(mtm);

    // Application menu (Cmd+W close window, Cmd+Q quit)
    let app_menu_item = NSMenuItem::new(mtm);
    let app_menu = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("RoMac"));
    let close_title = NSString::from_str("Close Window");
    let close_key = NSString::from_str("w");
    let close_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &close_title,
            Some(sel!(performClose:)),
            &close_key,
        )
    };
    app_menu.addItem(&close_item);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    let quit_title = NSString::from_str("Quit RoMac Login");
    let quit_key = NSString::from_str("q");
    let quit_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &quit_title,
            Some(sel!(terminate:)),
            &quit_key,
        )
    };
    app_menu.addItem(&quit_item);
    app_menu_item.setSubmenu(Some(&app_menu));
    main_menu.addItem(&app_menu_item);

    // Edit menu wired to nil-target responder chain so WKWebView handles Cmd+C/V/X/A/Z
    let edit_menu_item = NSMenuItem::new(mtm);
    let edit_menu = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str("Edit"));

    let undo_title = NSString::from_str("Undo");
    let z_key = NSString::from_str("z");
    let undo_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &undo_title,
            Some(sel!(undo:)),
            &z_key,
        )
    };
    edit_menu.addItem(&undo_item);

    let redo_title = NSString::from_str("Redo");
    let redo_item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &redo_title,
            Some(sel!(redo:)),
            &z_key,
        )
    };
    redo_item.setKeyEquivalentModifierMask(
        NSEventModifierFlags::Command | NSEventModifierFlags::Shift,
    );
    edit_menu.addItem(&redo_item);

    edit_menu.addItem(&NSMenuItem::separatorItem(mtm));

    for (title, action, key) in [
        ("Cut", sel!(cut:), "x"),
        ("Copy", sel!(copy:), "c"),
        ("Paste", sel!(paste:), "v"),
        ("Select All", sel!(selectAll:), "a"),
    ] {
        let item_title = NSString::from_str(title);
        let item_key = NSString::from_str(key);
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &item_title,
                Some(action),
                &item_key,
            )
        };
        edit_menu.addItem(&item);
    }

    edit_menu_item.setSubmenu(Some(&edit_menu));
    main_menu.addItem(&edit_menu_item);

    let app = NSApplication::sharedApplication(mtm);
    app.setMainMenu(Some(&main_menu));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefill_script_escapes_special_chars_and_guards_origin() {
        let script = build_login_prefill_script("user\"name\\1", "p'ass\nword</script>");
        assert!(script.contains(r#"window.location.hostname !== "www.roblox.com""#));
        assert!(script.contains(r#"!window.location.pathname.startsWith("/login")"#));
        assert!(script.contains(r#"var u = "user\"name\\1";"#));
        assert!(script.contains(r#"var p = "p'ass\nword</script>";"#));
        assert!(!script.contains(".submit("));
        assert!(!script.contains(".click("));
    }
}
