mod app_state;
mod crypto;
mod instance_manager;
mod login_webview;
mod models;
mod relaunch;
mod roblox_api;
mod storage;
mod ui;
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
        .with_title("RoMac — Roblox Account Manager for Mac");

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
