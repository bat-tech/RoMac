# RoMac — Roblox Account Manager for Mac

[![Latest Release](https://img.shields.io/github/v/release/bat-tech/RoMac?label=Release&color=0A84FF)](https://github.com/bat-tech/RoMac/releases/latest)
[![macOS Apple Silicon](https://img.shields.io/badge/macOS-Apple%20Silicon%20(M1--M4)-25282E)](https://github.com/bat-tech/RoMac/releases/latest)
[![CI](https://github.com/bat-tech/RoMac/actions/workflows/ci.yml/badge.svg)](https://github.com/bat-tech/RoMac/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-30D158)](LICENSE)
[![Buy Me a Coffee](https://img.shields.io/badge/Support-Buy%20Me%20a%20Coffee-F5C542)](https://buymeacoffee.com/nowbat)

**RoMac** is a free, open-source **Roblox Account Manager for macOS** (M1 / M2 / M3 / M4 Apple Silicon), built in pure Rust with `egui`/`eframe`. Designed as a fast, native macOS alternative to Windows Roblox Account Manager (RAM 3.7.2), RoMac lets you securely manage unlimited alt accounts and run **multiple Roblox instances simultaneously** using lightweight APFS copy-on-write app clones.

**Website:** https://bat-tech.github.io/RoMac/  
**Security Details:** [SECURITY.md](SECURITY.md)

## Screenshots

### Accounts & Multi-Instance Dashboard (Dark Appearance)
![RoMac Accounts Dashboard (Dark)](assets/screenshots/accounts-dark.png)

### Game Browser — Recent, Pinned & Search
![RoMac Game Browser](assets/screenshots/games-dark.png)

### Settings — Encrypted Vault & APFS Clones
![RoMac Settings](assets/screenshots/settings-dark.png)

### Native Light Appearance
![RoMac Accounts Dashboard (Light)](assets/screenshots/accounts-light.png)

## Features

- **Per-Account Cloned `Roblox.app` Multi-Instance:**
  - Automatically clones `/Applications/Roblox.app` using APFS copy-on-write (`cp -c -R`) into `~/Library/Application Support/romac/instances/Roblox (<username>).app` (near-zero extra disk usage).
  - Patches `Contents/Info.plist` with a unique `CFBundleIdentifier`, account-labeled `CFBundleDisplayName` (so each Dock icon shows the account's username), and `LSMultipleInstancesProhibited = false`, clears quarantine attributes, and applies an ad-hoc signature.
  - Automatically detects Roblox client updates via `CFBundleVersion` and rebuilds stale clones.
- **Account Management & Encrypted Vault:**
  - **Browser Login:** Opens an isolated incognito `WKWebView` window (`--login-window`) and automatically captures `.ROBLOSECURITY`.
  - **Manual Cookie Import:** Paste single or multi-line `.ROBLOSECURITY` cookies (supports raw tokens, `.ROBLOSECURITY=...`, or `user:pass:cookie` lines).
  - **Encrypted Storage:** AES-256-GCM encrypted `vault.enc` (`0600` permissions) with AAD binding, unlocked automatically via **macOS Keychain** by default or optionally via **Master Password** (Argon2id), switchable in Settings.
  - **Organization & Badges:** Groups, aliases, notes, search filter, sorting (`Group + Name`, `Username`, `Alias`, `Last Used`, `Status`), cached avatar headshots, live presence (`In Game`, `Online`, `In Studio`, `Offline`), running PID badges, and cookie age warnings.
- **Launching, Bulk Actions, Follow & Auto-Relaunch:**
  - Launch by **Place ID**, **Game URL**, **Job ID**, **VIP / Private Server link**, or modern `roblox.com/share?code=...&type=Server` links.
  - **Bulk Launch** with configurable stagger delay, **Kill Selected**, and **Kill All**.
  - **Follow User:** Follow any Roblox user (or pick one of your saved accounts) into their active server.
  - **Auto-Relaunch:** Global + per-account toggle monitoring process liveness and Presence API status with configurable grace period, disconnect strike threshold, and cooldown.
- **Game Browser:**
  - **Recent & Pinned** games, **Favorites** (per account), and **Search / Place ID** lookup with cached icons and one-click launch.

## Installation (DMG Release)

1. Download the latest `RoMac-*-arm64.dmg` from [GitHub Releases](https://github.com/bat-tech/RoMac/releases/latest).
2. Open the `.dmg` and drag **RoMac.app** into **Applications**.
3. Because this open-source build is ad-hoc signed (without a paid Apple Developer ID), clear macOS Gatekeeper quarantine once before first launch:
   ```bash
   xattr -cr /Applications/RoMac.app
   ```
4. Launch **RoMac** from Applications.

*(Requires [Roblox](https://www.roblox.com/) installed at `/Applications/Roblox.app`.)*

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
- Apple Silicon Mac (macOS 12+) with Xcode Command Line Tools
- [Rust toolchain](https://rustup.rs/) (`rustc` / `cargo`)

### Run or Package
```bash
# Run directly
cargo run --release

# Build RoMac.app
chmod +x scripts/bundle_app.sh scripts/build_dmg.sh
./scripts/bundle_app.sh

# Build RoMac.app + RoMac-0.1.0-arm64.dmg
./scripts/build_dmg.sh
```

## Support

If you find RoMac useful, you can support development on [Buy Me a Coffee](https://buymeacoffee.com/nowbat).

## License

MIT — see [LICENSE](LICENSE).
