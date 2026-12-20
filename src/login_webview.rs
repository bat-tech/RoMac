use anyhow::{Context, Result};
use std::io::Write;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use url::Url;
use wry::WebViewBuilder;

pub const LOGIN_WINDOW_ARG: &str = "--login-window";
const COOKIE_PREFIX: &str = "RAM_COOKIE:";

pub fn run_login_window() -> Result<()> {
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("Roblox Login — RoMac")
        .with_inner_size(LogicalSize::new(520.0, 720.0))
        .build(&event_loop)
        .context("Failed to create login window")?;

    let webview = WebViewBuilder::new()
        .with_incognito(true)
        .with_navigation_handler(|raw_url| {
            Url::parse(&raw_url)
                .map(|u| u.scheme() == "https")
                .unwrap_or(false)
        })
        .with_url("https://www.roblox.com/login")
        .build(&window)
        .context("Failed to create webview login session")?;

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

pub async fn spawn_login_window_async() -> Result<Option<String>> {
    let exe = std::env::current_exe().context("Failed to resolve current executable path")?;
    let mut cmd = Command::new(exe);
    cmd.arg(LOGIN_WINDOW_ARG)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd
        .spawn()
        .context("Failed to launch browser login window")?;

    let stdout = child
        .stdout
        .take()
        .context("Failed to capture login window stdout")?;
    let mut reader = BufReader::new(stdout).lines();

    let mut captured = None;
    while let Ok(Some(line)) = reader.next_line().await {
        if let Some(rest) = line.strip_prefix(COOKIE_PREFIX) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                captured = Some(trimmed.to_string());
                break;
            }
        }
    }

    let _ = child.wait().await;
    Ok(captured)
}
