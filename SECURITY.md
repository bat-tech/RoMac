# Security Policy

## Security Architecture

RoMac is built so that your `.ROBLOSECURITY` session cookies never leave your Mac except when communicating directly with official Roblox APIs over HTTPS.

- **Local-Only Encrypted Vault:**
  - Account cookies are encrypted at rest in `~/Library/Application Support/romac/vault.enc` using **AES-256-GCM** with authenticated associated data (AAD) binding the vault version, unlock mode, and salt.
  - **macOS Keychain Mode (Default):** A random 256-bit key is generated and stored in your macOS Keychain (`com.ram-mac.vault`).
  - **Master Password Mode (Optional):** Keys are derived via **Argon2id** (`64 MiB` memory, `t=3`, `p=1`) with a random 128-bit salt.
  - Locking the vault immediately zeroizes decrypted keys and in-memory cookies in both the UI and background worker.
- **Strict File & Directory Permissions:**
  - Data directories (`romac/`, `instances/`, `cache/images/`) are created with `0700` permissions.
  - Vault and configuration files are written atomically using randomized temporary files with `0600` permissions.
- **Zero Telemetry & Strict Network Controls:**
  - RoMac has **no analytics, no telemetry, and no third-party backend servers**.
  - All HTTP requests enforce **HTTPS-only** with redirects disabled (`Policy::none()`) so `.ROBLOSECURITY` cookies can never be downgraded to HTTP or leaked via redirects.
  - Image downloads allowlist only `https://` `*.rbxcdn.com` / `*.roblox.com` hosts and cap payloads at `5 MiB` (`1024x1024` max texture).
  - Cookie headers reject control characters (`\r`, `\n`, `\0`) to prevent header injection.
- **Isolated Browser Login (`--login-window`):**
  - Uses an ephemeral/incognito `WKWebView` session (`nonPersistentDataStore`) restricted to `https://` navigations.
  - Only captures `.ROBLOSECURITY` cookies marked `Secure` on `roblox.com` or `*.roblox.com`.
- **Single-Use Launch Tickets & Redacted Logs:**
  - Launching exchanges `.ROBLOSECURITY` for a single-use `rbx-authentication-ticket`; raw cookies are never written to cloned `Roblox.app` bundles or passed on `open` command lines.
  - `Account`'s `Debug` implementation outputs `[REDACTED]` in place of cookies.
- **Reproducible Builds:**
  - Official release `.dmg` artifacts are compiled directly on GitHub Actions macOS Apple Silicon runners from the public source tree.

## Reporting a Vulnerability

If you discover a security vulnerability in RoMac, please do **not** post exploit details publicly in an issue. Instead:

1. Use **GitHub Private Vulnerability Reporting** (`Security` -> `Advisories` -> `Report a vulnerability` on https://github.com/bat-tech/RoMac/security/advisories/new), or
2. Open a minimal issue requesting a private contact channel without sharing sensitive details.

We will acknowledge reports promptly and release a patch along with a reproducible GitHub Actions build.
