# RoMac — Roblox Account Manager (macOS & Windows)

[![Latest Release](https://img.shields.io/github/v/release/bat-tech/RoMac?label=Release&color=0A84FF)](https://github.com/bat-tech/RoMac/releases/latest)
[![macOS Apple Silicon](https://img.shields.io/badge/macOS-Apple%20Silicon%20(M1--M4)-25282E)](https://github.com/bat-tech/RoMac/releases/latest)
[![Windows x64](https://img.shields.io/badge/Windows-x64%20(10%2F11)-0078D4)](https://github.com/bat-tech/RoMac/releases/latest)
[![CI](https://github.com/bat-tech/RoMac/actions/workflows/ci.yml/badge.svg)](https://github.com/bat-tech/RoMac/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-30D158)](LICENSE)
[![Buy Me a Coffee](https://img.shields.io/badge/Support-Buy%20Me%20a%20Coffee-F5C542)](https://buymeacoffee.com/nowbat)

**RoMac** is a free, open-source **Roblox Account Manager** for **macOS** (Apple Silicon M1–M4) and **Windows** (x64, Windows 10/11), built in pure Rust with `egui`/`eframe`. Designed as a fast, secure alternative to Windows Roblox Account Manager (RAM 3.7.2), RoMac lets you manage unlimited alt accounts and run **multiple Roblox instances simultaneously** — using lightweight APFS copy-on-write app clones on macOS and the native singleton mutex on Windows.

**Website:** https://bat-tech.github.io/RoMac/  
**Security Details:** [SECURITY.md](SECURITY.md)

## Screenshots

### Accounts & Multi-Instance Dashboard (Dark Appearance)
![RoMac Accounts Dashboard (Dark)](assets/screenshots/accounts-dark.png)

### Game Browser — Recent, Pinned & Search
![RoMac Game Browser](assets/screenshots/games-dark.png)

### Settings — Encrypted Vault & APFS Clones
![RoMac Settings](assets/screenshots/settings-dark.png)

## Features

- **Cross-Platform Multi-Instance Support:**
  - **macOS:** Automatically clones `/Applications/Roblox.app` using APFS copy-on-write (`cp -c -R`) into `~/Library/Application Support/romac/instances/Roblox (<username>).app` (near-zero extra disk usage) while preserving Roblox's official Apple Developer ID signature (no `Info.plist` edits, no Keychain password prompts). Tracks metadata in an external sidecar file, spawns each clone directly with `-protocolString`, deduplicates launches, and auto-rebuilds stale clones on Roblox updates.
  - **Windows:** Holds the `ROBLOX_singletonEvent` / `ROBLOX_singletonMutex` named mutexes so multiple `RobloxPlayerBeta.exe` clients run simultaneously without duplicating game files, with automatic `Versions` folder detection and `RobloxPlayerLauncher.exe` updates.
- **Account Management & Encrypted Vault:**
  - **Browser Login & Bulk Login Queue:** Opens an isolated incognito WebView window (`WKWebView` on macOS with full `Cmd+C/V/X/A/Z` Edit menu support, WebView2 on Windows) and automatically captures `.ROBLOSECURITY`. **Bulk Login** queues `username:password` lines sequentially with stdin-fed auto-fill, 1-click copy buttons, skip/retry/stop controls, and in-memory zeroization.
  - **Manual Cookie Import:** Paste single or multi-line `.ROBLOSECURITY` cookies (supports raw tokens, `.ROBLOSECURITY=...`, or `user:pass:cookie` lines).
  - **Encrypted Storage:** AES-256-GCM encrypted `vault.enc` (`0600` permissions on macOS) with AAD binding, unlocked automatically via **macOS Keychain** / **Windows Credential Manager** by default or optionally via **Master Password** (Argon2id), switchable in Settings.
  - **Organization & Status:** Groups, aliases, notes, search filter, sorting (`Group + Name`, `Username`, `Alias`, `Last Used`, `Status`), cached avatar headshots, fast **Refresh Status** button (presence + running instances + avatars) and separate **Validate** action, live presence (`In Game`, `Online`, `In Studio`, `Offline`), running PID badges, and cookie age warnings.
- **Launching, Bulk Actions, Follow & Auto-Relaunch:**
  - Launch by **Place ID**, **Game URL**, **Job ID**, **VIP / Private Server link**, or modern `roblox.com/share?code=...&type=Server` links.
  - **Bulk Launch** with configurable stagger delay, **Kill Selected**, and **Kill All**.
  - **Follow User:** Follow any Roblox user (or pick one of your saved accounts) into their active server.
  - **Auto-Relaunch:** Global + per-account toggle monitoring process liveness and Presence API status with configurable grace period, disconnect strike threshold, and cooldown.
- **Game Browser:**
  - **Recent & Pinned** games, **Favorites** (per account), and **Search / Place ID** lookup with cached icons and one-click launch.

## Installation

### macOS (DMG Release)
1. Download the latest `RoMac-*-arm64.dmg` from [GitHub Releases](https://github.com/bat-tech/RoMac/releases/latest).
2. Open the `.dmg` and drag **RoMac.app** into **Applications**.
3. Because this open-source build is ad-hoc signed (without a paid Apple Developer ID), clear macOS Gatekeeper quarantine once before first launch:
   ```bash
   xattr -cr /Applications/RoMac.app
   ```
4. Launch **RoMac** from Applications.

*(Requires [Roblox](https://www.roblox.com/) installed at `/Applications/Roblox.app`.)*

### Windows (ZIP Release)
1. Download the latest `RoMac-*-windows-x64.zip` from [GitHub Releases](https://github.com/bat-tech/RoMac/releases/latest).
2. Extract **RoMac.exe** to any folder and run it.
3. If Windows SmartScreen warns on an unsigned open-source binary, click **More info → Run anyway**.

*(Requires [Roblox](https://www.roblox.com/) installed on Windows; Microsoft Edge WebView2 Runtime is required for Browser Login and is pre-installed on Windows 11.)*

## FAQ

### How do I run multiple Roblox accounts on Mac (M1/M2/M3/M4)?
Add your accounts in RoMac (via **Browser Login** or **Import**), select the accounts you want to run, enter a Place ID, game URL, VIP server link, or Follow User target in the bottom launch bar, and click **Launch Selected**. RoMac automatically creates an isolated `Roblox (<username>).app` clone per account and launches each with its own single-use authentication ticket.

### Is RoMac safe? Does it send my `.ROBLOSECURITY` cookie anywhere?
Yes — RoMac is 100% open-source with zero telemetry or third-party servers. Your cookies are stored only on your Mac inside an `AES-256-GCM` encrypted `vault.enc` (`0600` permissions) protected by macOS Keychain or Argon2id Master Password. Network requests go strictly over HTTPS to `*.roblox.com` with redirects disabled. See [SECURITY.md](SECURITY.md) for full details.

### Do cloned `Roblox (<username>).app` bundles take up extra disk space?
No meaningful extra space on APFS-formatted Macs (all modern Macs). RoMac uses `cp -c -R` (APFS copy-on-write cloning), so cloned bundles share underlying read-only blocks with `/Applications/Roblox.app` and only use a few kilobytes for their patched `Info.plist`.

### Why does macOS ask me to run `xattr -cr /Applications/RoMac.app` on first launch?
Open-source apps distributed without a paid Apple Developer ID notarization trigger macOS Gatekeeper's `com.apple.quarantine` check when downloaded from a browser. Clearing the quarantine attribute once with `xattr -cr /Applications/RoMac.app` (or building from source yourself) allows macOS to launch it cleanly.

## Security Architecture

- **Vault Cryptography:** AES-256-GCM with AAD metadata binding and Argon2id (`64 MiB`, `t=3`, `p=1`) in Master Password mode; sensitive keys and plaintext buffers are zeroized after use.
- **Strict File Permissions:** App data directories are created with `0700` permissions and files written atomically with `0600` permissions.
- **Network & WebView Hardening:** All API requests enforce HTTPS with redirects disabled (`Policy::none()`), cookie headers reject control-character injection, image downloads are host-allowlisted (`*.rbxcdn.com` / `*.roblox.com`) and size-capped, and browser login captures `.ROBLOSECURITY` only for `https://*.roblox.com` `Secure` cookies.

## Building from Source

### Prerequisites
- [Rust toolchain](https://rustup.rs/) (`rustc` / `cargo`)
- **macOS:** Apple Silicon Mac (macOS 12+) with Xcode Command Line Tools
- **Windows:** Windows 10/11 (x64) with MSVC Build Tools

### Run or Package
```bash
# Run directly
cargo run --release

# macOS: Build RoMac.app + RoMac-0.2.0-arm64.dmg
chmod +x scripts/bundle_app.sh scripts/build_dmg.sh
./scripts/bundle_app.sh
./scripts/build_dmg.sh
```
```powershell
# Windows: Build target\bundle\RoMac-0.2.0-windows-x64.zip
./scripts/build_windows.ps1
```

## Support

If you find RoMac useful, you can support development on [Buy Me a Coffee](https://buymeacoffee.com/nowbat).

## License

MIT — see [LICENSE](LICENSE).
