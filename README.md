# RoMac — Roblox Account Manager for Mac

A fast, pure-Rust macOS Roblox Account Manager built with `egui`/`eframe`, inspired by [ic3w0lf22's Roblox Account Manager](https://github.com/ic3w0lf22/Roblox-Account-Manager/releases/tag/3.7.2) and built natively for Apple Silicon macOS multi-instancing.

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
  - Patches `Contents/Info.plist` with a unique `CFBundleIdentifier`, account-labeled `CFBundleDisplayName`, and `LSMultipleInstancesProhibited = false`, clears quarantine attributes, and applies an ad-hoc signature.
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

1. Download `RoMac-0.1.0-arm64.dmg` from the [GitHub Releases](https://github.com/bat-tech/RoMac/releases) page.
2. Open the `.dmg` and drag **RoMac.app** into **Applications**.
3. Because this open-source build is ad-hoc signed (without a paid Apple Developer ID), clear macOS Gatekeeper quarantine once before first launch:
   ```bash
   xattr -cr /Applications/RoMac.app
   ```
4. Launch **RoMac** from Applications.

*(Requires [Roblox](https://www.roblox.com/) installed at `/Applications/Roblox.app`.)*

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
