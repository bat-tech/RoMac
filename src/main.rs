#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod app_state;
mod bitwarden;
mod crypto;
mod instance_manager;
mod login_webview;
mod models;
mod platform;
mod relaunch;
mod roblox_api;
mod storage;
mod ui;
mod updater;
mod worker;

use anyhow::Result;
use login_webview::LOGIN_WINDOW_ARG;
use storage::AppPaths;
use ui::RamMacApp;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("romac {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if args.iter().any(|a| a == LOGIN_WINDOW_ARG) {
        return login_webview::run_login_window();
    }

    #[cfg(feature = "demo-capture")]
    if let Some(pos) = args.iter().position(|a| a == "--capture-demo") {
        let tab_arg = args.get(pos + 1).map(|s| s.as_str()).unwrap_or("accounts");
        let out_arg = args
            .get(pos + 2)
            .map(|s| {
                if s == "dark" || s == "light" {
                    args.get(pos + 3)
                        .map(std::path::PathBuf::from)
                        .unwrap_or_else(|| std::path::PathBuf::from("assets/screenshots/demo.png"))
                } else {
                    std::path::PathBuf::from(s)
                }
            })
            .unwrap_or_else(|| std::path::PathBuf::from("assets/screenshots/demo.png"));

        let tab = match tab_arg {
            "games" => app_state::MainTab::Games,
            "settings" => app_state::MainTab::Settings,
            _ => app_state::MainTab::Accounts,
        };
        let cfg = ui::DemoCaptureConfig {
            tab,
            output_path: out_arg,
        };

        let mut viewport = egui::ViewportBuilder::default()
            .with_inner_size([1060.0, 680.0])
            .with_resizable(false)
            .with_title(platform::app_window_title());
        if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
            viewport = viewport.with_icon(icon);
        }
        return eframe::run_native(
            "RoMac",
            eframe::NativeOptions {
                viewport,
                ..Default::default()
            },
            Box::new(move |cc| Ok(Box::new(RamMacApp::new_demo(cc, cfg)))),
        )
        .map_err(|e| anyhow::anyhow!("eframe error: {e}"));
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "romac=info".into()),
        )
        .init();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _guard = rt.enter();

    let paths = AppPaths::resolve()?;

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1060.0, 680.0])
        .with_min_inner_size([840.0, 520.0])
        .with_title(platform::app_window_title());

    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "RoMac",
        native_options,
        Box::new(move |cc| Ok(Box::new(RamMacApp::new(cc, paths)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))?;

    Ok(())
}
