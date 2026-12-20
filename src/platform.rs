use anyhow::{bail, Context, Result};
use std::path::PathBuf;

pub fn open_external_url(url: &str) -> Result<()> {
    if url.trim().is_empty() || url.chars().any(|c| c.is_control()) {
        bail!("URL contains invalid characters");
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(url)
            .spawn()
            .context("Failed to open URL via /usr/bin/open")?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let target: Vec<u16> = OsStr::new(url).encode_wide().chain(Some(0)).collect();
        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as usize) <= 32 {
            bail!("Failed to open URL in default browser (ShellExecuteW code {})", res as usize);
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("Failed to open URL via xdg-open")?;
        Ok(())
    }
}

pub fn keychain_name() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macOS Keychain"
    }
    #[cfg(target_os = "windows")]
    {
        "Windows Credential Manager"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "System Keyring"
    }
}

pub fn default_roblox_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        PathBuf::from("/Applications/Roblox.app")
    }
    #[cfg(target_os = "windows")]
    {
        dirs::data_local_dir()
            .map(|d| d.join("Roblox").join("Versions"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)\Roblox\Versions"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        PathBuf::new()
    }
}

pub fn app_window_title() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "RoMac — Roblox Account Manager for Mac"
    }
    #[cfg(target_os = "windows")]
    {
        "RoMac — Roblox Account Manager for Windows"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "RoMac — Roblox Account Manager"
    }
}
