use crate::bitwarden::PasskeyMaterial;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LoginPrefill {
    pub username: Option<String>,
    pub password: Option<String>,
    pub passkey: Option<PasskeyMaterial>,
    #[serde(default)]
    pub silent_passkey: bool,
}

#[derive(Debug, Clone, Copy)]
enum LoginUiEvent {
    ShowWindow,
    PasskeyRequested,
    PasskeySigned,
}

impl Zeroize for LoginPrefill {
    fn zeroize(&mut self) {
        if let Some(p) = &mut self.password {
            p.zeroize();
        }
        if let Some(pk) = &mut self.passkey {
            pk.zeroize();
        }
    }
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

pub fn build_login_init_script(prefill: &LoginPrefill) -> String {
    let mut parts = Vec::new();

    if prefill.passkey.is_none() && (prefill.username.is_some() || prefill.password.is_some()) {
        let user_js = serde_json::to_string(prefill.username.as_deref().unwrap_or(""))
            .unwrap_or_else(|_| "\"\"".to_string());
        let pass_js = serde_json::to_string(prefill.password.as_deref().unwrap_or(""))
            .unwrap_or_else(|_| "\"\"".to_string());
        parts.push(format!(
            r#"(function() {{
  if (window.location.hostname !== "www.roblox.com" || !window.location.pathname.startsWith("/login")) {{
    return;
  }}
  var u = {user_js};
  var p = {pass_js};
  var setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value");
  function setNative(el, val) {{
    if (!val) return;
    if (setter && setter.set) {{
      setter.set.call(el, val);
    }} else {{
      el.value = val;
    }}
    el.dispatchEvent(new Event("input", {{ bubbles: true }}));
    el.dispatchEvent(new Event("change", {{ bubbles: true }}));
  }}
  var filledUser = !u;
  var filledPass = !p;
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
        ));
    }

    if let Some(pk) = &prefill.passkey {
        let cred_id_js =
            serde_json::to_string(&pk.credential_id_b64u).unwrap_or_else(|_| "\"\"".to_string());
        let key_b64_js =
            serde_json::to_string(&pk.key_pkcs8_b64).unwrap_or_else(|_| "\"\"".to_string());
        let rp_id_js = serde_json::to_string(&pk.rp_id).unwrap_or_else(|_| "\"\"".to_string());
        let uh_b64u_js =
            serde_json::to_string(&pk.user_handle_b64u).unwrap_or_else(|_| "\"\"".to_string());
        let counter = pk.counter;

        parts.push(format!(
            r#"(function() {{
  var host = window.location.hostname.toLowerCase();
  if (host !== "roblox.com" && !host.endsWith(".roblox.com")) {{
    return;
  }}
  var pk = {{
    credentialIdB64u: {cred_id_js},
    keyPkcs8B64: {key_b64_js},
    rpId: {rp_id_js},
    userHandleB64u: {uh_b64u_js},
    counter: {counter}
  }};

  function b64ToBytes(b64) {{
    var bin = atob(b64);
    var out = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }}
  function b64uToBytes(b64u) {{
    if (!b64u) return new Uint8Array(0);
    var s = b64u.replace(/-/g, "+").replace(/_/g, "/");
    while (s.length % 4) s += "=";
    return b64ToBytes(s);
  }}
  function bytesToB64u(buf) {{
    var bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
    var bin = "";
    for (var i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }}
  function toBytes(src) {{
    if (src instanceof ArrayBuffer) return new Uint8Array(src);
    if (ArrayBuffer.isView(src)) return new Uint8Array(src.buffer, src.byteOffset, src.byteLength);
    return new Uint8Array(0);
  }}
  function encodeDerInt(bytes) {{
    var i = 0;
    while (i < bytes.length - 1 && bytes[i] === 0) i++;
    var trimmed = bytes.slice(i);
    if (trimmed[0] & 0x80) {{
      var padded = new Uint8Array(trimmed.length + 1);
      padded[0] = 0;
      padded.set(trimmed, 1);
      return padded;
    }}
    return trimmed;
  }}
  function p1363ToDer(rawSig) {{
    var sig = toBytes(rawSig);
    if (sig.length !== 64) return sig;
    var r = encodeDerInt(sig.slice(0, 32));
    var s = encodeDerInt(sig.slice(32, 64));
    var out = new Uint8Array(2 + 2 + r.length + 2 + s.length);
    var p = 0;
    out[p++] = 0x30;
    out[p++] = 2 + r.length + 2 + s.length;
    out[p++] = 0x02;
    out[p++] = r.length;
    out.set(r, p); p += r.length;
    out[p++] = 0x02;
    out[p++] = s.length;
    out.set(s, p);
    return out;
  }}

  function notifyHost(msg) {{
    try {{
      if (window.ipc && typeof window.ipc.postMessage === "function") {{
        window.ipc.postMessage(msg);
      }}
    }} catch (_) {{}}
  }}

  var passkeyRequested = false;
  var passkeySigned = false;
  var signAttempts = 0;

  if (typeof window.PublicKeyCredential !== "function") {{
    window.PublicKeyCredential = function() {{}};
  }}
  window.PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable = function() {{
    return Promise.resolve(true);
  }};
  window.PublicKeyCredential.isConditionalMediationAvailable = function() {{
    return Promise.resolve(true);
  }};

  var credsObj = navigator.credentials;
  if (!credsObj) {{
    credsObj = {{}};
    try {{
      Object.defineProperty(navigator, "credentials", {{ value: credsObj, configurable: true }});
    }} catch (_) {{}}
  }}
  var protoGet = (window.CredentialsContainer && window.CredentialsContainer.prototype && typeof window.CredentialsContainer.prototype.get === "function")
    ? window.CredentialsContainer.prototype.get
    : null;
  var origGet = typeof credsObj.get === "function"
    ? credsObj.get.bind(credsObj)
    : (protoGet ? protoGet.bind(credsObj) : null);

  async function handleGet(options) {{
    if (!options || !options.publicKey) {{
      return origGet ? origGet(options) : null;
    }}
    if (options.signal && options.signal.aborted) {{
      return Promise.reject(new DOMException("Aborted", "AbortError"));
    }}
    var pkOpts = options.publicKey;
    var reqRpId = (pkOpts.rpId || window.location.hostname).toLowerCase();
    var rpOk = reqRpId === pk.rpId ||
      (host === reqRpId || host.endsWith("." + reqRpId)) &&
      (reqRpId === "roblox.com" || reqRpId === pk.rpId || pk.rpId.endsWith("." + reqRpId));
    if (!rpOk) {{
      return origGet ? origGet(options) : Promise.reject(new DOMException("RP ID mismatch", "NotAllowedError"));
    }}
    if (Array.isArray(pkOpts.allowCredentials) && pkOpts.allowCredentials.length > 0) {{
      var matched = pkOpts.allowCredentials.some(function(c) {{
        return bytesToB64u(toBytes(c.id)) === pk.credentialIdB64u;
      }});
      if (!matched) {{
        notifyHost("show");
        return origGet ? origGet(options) : Promise.reject(new DOMException("No matching passkey", "NotAllowedError"));
      }}
    }}

    signAttempts += 1;
    if (signAttempts > 2) {{
      notifyHost("show");
      return Promise.reject(new DOMException("Passkey retry limit", "NotAllowedError"));
    }}

    passkeyRequested = true;
    notifyHost("passkey_requested");

    var enc = new TextEncoder();
    var challengeB64u = bytesToB64u(toBytes(pkOpts.challenge));
    var clientDataJson = JSON.stringify({{
      type: "webauthn.get",
      challenge: challengeB64u,
      origin: window.location.origin,
      crossOrigin: false
    }});
    var clientDataBytes = enc.encode(clientDataJson);
    var rpIdHash = new Uint8Array(await window.crypto.subtle.digest("SHA-256", enc.encode(reqRpId)));
    var clientDataHash = new Uint8Array(await window.crypto.subtle.digest("SHA-256", clientDataBytes));

    var authData = new Uint8Array(37);
    authData.set(rpIdHash, 0);
    authData[32] = 0x1D; // UP | UV | BE | BS
    var view = new DataView(authData.buffer);
    view.setUint32(33, pk.counter >>> 0, false);

    var signedInput = new Uint8Array(authData.length + clientDataHash.length);
    signedInput.set(authData, 0);
    signedInput.set(clientDataHash, authData.length);

    var keyDer = b64ToBytes(pk.keyPkcs8B64);
    var cryptoKey = await window.crypto.subtle.importKey(
      "pkcs8",
      keyDer.buffer,
      {{ name: "ECDSA", namedCurve: "P-256" }},
      false,
      ["sign"]
    );
    var rawSig = await window.crypto.subtle.sign(
      {{ name: "ECDSA", hash: "SHA-256" }},
      cryptoKey,
      signedInput
    );
    var derSig = p1363ToDer(rawSig);
    var rawId = b64uToBytes(pk.credentialIdB64u);
    var userHandleBytes = pk.userHandleB64u ? b64uToBytes(pk.userHandleB64u) : null;

    var response = {{
      clientDataJSON: clientDataBytes.buffer,
      authenticatorData: authData.buffer,
      signature: derSig.buffer,
      userHandle: userHandleBytes ? userHandleBytes.buffer : null
    }};
    var idStr = pk.credentialIdB64u;
    var cred = {{
      id: idStr,
      rawId: rawId.buffer,
      type: "public-key",
      authenticatorAttachment: "platform",
      response: response,
      getClientExtensionResults: function() {{ return {{}}; }},
      toJSON: function() {{
        return {{
          id: idStr,
          rawId: idStr,
          type: "public-key",
          authenticatorAttachment: "platform",
          response: {{
            clientDataJSON: bytesToB64u(clientDataBytes),
            authenticatorData: bytesToB64u(authData),
            signature: bytesToB64u(derSig),
            userHandle: userHandleBytes ? bytesToB64u(userHandleBytes) : null
          }},
          clientExtensionResults: {{}}
        }};
      }}
    }};
    try {{
      if (typeof AuthenticatorAssertionResponse !== "undefined" && AuthenticatorAssertionResponse.prototype) {{
        Object.setPrototypeOf(response, AuthenticatorAssertionResponse.prototype);
      }}
    }} catch (_) {{}}
    try {{
      if (typeof PublicKeyCredential !== "undefined" && PublicKeyCredential.prototype) {{
        Object.setPrototypeOf(cred, PublicKeyCredential.prototype);
      }}
    }} catch (_) {{}}

    if (pk.counter > 0) pk.counter = (pk.counter + 1) >>> 0;
    passkeySigned = true;
    notifyHost("passkey_signed");
    return cred;
  }}

  try {{
    if (window.CredentialsContainer && window.CredentialsContainer.prototype) {{
      Object.defineProperty(window.CredentialsContainer.prototype, "get", {{
        value: handleGet,
        configurable: true,
        writable: true
      }});
    }}
  }} catch (_) {{}}
  try {{
    Object.defineProperty(credsObj, "get", {{ value: handleGet, configurable: true, writable: true }});
  }} catch (_) {{
    credsObj.get = handleGet;
  }}

  if (window.location.hostname === "www.roblox.com" && window.location.pathname.startsWith("/login")) {{
    function isVisible(el) {{
      if (!el) return false;
      var style = window.getComputedStyle ? window.getComputedStyle(el) : null;
      if (style && (style.display === "none" || style.visibility === "hidden" || style.opacity === "0")) {{
        return false;
      }}
      return el.offsetWidth > 0 && el.offsetHeight > 0;
    }}

    var ticks = 0;
    var focusedInput = false;
    var clickedPasskeyBtn = false;
    var excludedTerms = ["password", "forgot", "help", "learn", "support", "create", "add"];

    var watcher = window.setInterval(function() {{
      ticks += 1;

      var captchaEls = document.querySelectorAll(
        'iframe[src*="arkose"], iframe[src*="funcaptcha"], iframe[src*="captcha"], #arkose-iframe, [data-testid*="captcha"]'
      );
      for (var i = 0; i < captchaEls.length; i++) {{
        if (isVisible(captchaEls[i])) {{
          notifyHost("show");
          window.clearInterval(watcher);
          return;
        }}
      }}

      var errEls = document.querySelectorAll('.login-error, #login-form-error, .form-error, [role="alert"]');
      for (var j = 0; j < errEls.length; j++) {{
        if (isVisible(errEls[j]) && (errEls[j].textContent || "").trim().length > 0) {{
          notifyHost("show");
          window.clearInterval(watcher);
          return;
        }}
      }}

      if (!passkeyRequested) {{
        if (ticks >= 2 && !focusedInput) {{
          var uEl = document.getElementById("login-username") || document.querySelector('input[autocomplete*="webauthn"]');
          if (uEl) {{
            focusedInput = true;
            try {{ uEl.focus(); }} catch (_) {{}}
            try {{ uEl.dispatchEvent(new Event("focus", {{ bubbles: true }})); }} catch (_) {{}}
          }}
        }}
        if (ticks >= 5 && !clickedPasskeyBtn) {{
          var candidates = document.querySelectorAll('button, a, [role="button"]');
          for (var k = 0; k < candidates.length; k++) {{
            var btn = candidates[k];
            if (!isVisible(btn) || btn.disabled) continue;
            var txt = (btn.textContent || "").trim().toLowerCase();
            if (!txt.includes("passkey")) continue;
            var blocked = excludedTerms.some(function(term) {{ return txt.includes(term); }});
            if (blocked) continue;
            clickedPasskeyBtn = true;
            btn.click();
            break;
          }}
        }}
        if (ticks >= 14) {{
          notifyHost("show");
          window.clearInterval(watcher);
          return;
        }}
      }}

      if (passkeySigned || ticks >= 20) {{
        window.clearInterval(watcher);
      }}
    }}, 350);
  }}
}})();"#
        ));
    }

    parts.join("\n")
}

pub fn run_login_window() -> Result<()> {
    let wants_prefill = std::env::args().any(|a| a == LOGIN_PREFILL_ARG);
    let mut silent_passkey = false;
    let mut prefill_script = if wants_prefill {
        read_prefill_from_stdin().map(|mut creds| {
            silent_passkey = creds.silent_passkey && creds.passkey.is_some();
            let s = build_login_init_script(&creds);
            creds.zeroize();
            s
        })
    } else {
        None
    };

    let event_loop = EventLoopBuilder::<LoginUiEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    #[cfg(target_os = "macos")]
    install_macos_edit_menu();

    let window = WindowBuilder::new()
        .with_title("Roblox Login — RoMac")
        .with_inner_size(LogicalSize::new(520.0, 720.0))
        .with_visible(!silent_passkey)
        .build(&event_loop)
        .context("Failed to create login window")?;

    let mut builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_ipc_handler(move |req| match req.body().as_str() {
            "show" => {
                let _ = proxy.send_event(LoginUiEvent::ShowWindow);
            }
            "passkey_requested" => {
                let _ = proxy.send_event(LoginUiEvent::PasskeyRequested);
            }
            "passkey_signed" => {
                let _ = proxy.send_event(LoginUiEvent::PasskeySigned);
            }
            _ => {}
        })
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

    let mut next_poll = Instant::now() + Duration::from_millis(250);
    let mut emitted = false;
    let mut revealed = !silent_passkey;
    let mut reveal_deadline = Instant::now() + Duration::from_secs(6);

    event_loop.run(move |event, _, control_flow| {
        let wait_until = if revealed {
            next_poll
        } else {
            next_poll.min(reveal_deadline)
        };
        *control_flow = ControlFlow::WaitUntil(wait_until);

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(LoginUiEvent::PasskeyRequested) => {}
            Event::UserEvent(LoginUiEvent::PasskeySigned) => {
                if !revealed {
                    reveal_deadline = Instant::now() + Duration::from_secs(5);
                }
            }
            Event::UserEvent(LoginUiEvent::ShowWindow) => {
                if !revealed && !emitted {
                    window.set_visible(true);
                    window.set_focus();
                    revealed = true;
                }
            }
            Event::MainEventsCleared => {
                let now = Instant::now();
                if now >= next_poll && !emitted {
                    next_poll = now + Duration::from_millis(250);
                    if let Some(cookie_val) = poll_roblosecurity(&webview) {
                        emitted = true;
                        println!("{COOKIE_PREFIX}{cookie_val}");
                        let _ = std::io::stdout().flush();
                        *control_flow = ControlFlow::Exit;
                    }
                }
                if !revealed && !emitted && now >= reveal_deadline {
                    window.set_visible(true);
                    window.set_focus();
                    revealed = true;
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
    prefill: Option<LoginPrefill>,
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

    if let Some(mut data) = prefill {
        let mut payload = serde_json::to_vec(&data)?;
        data.zeroize();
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
        let script = build_login_init_script(&LoginPrefill {
            username: Some("user\"name\\1".into()),
            password: Some("p'ass\nword</script>".into()),
            passkey: None,
            silent_passkey: false,
        });
        assert!(script.contains(r#"window.location.hostname !== "www.roblox.com""#));
        assert!(script.contains(r#"!window.location.pathname.startsWith("/login")"#));
        assert!(script.contains(r#"var u = "user\"name\\1";"#));
        assert!(script.contains(r#"var p = "p'ass\nword</script>";"#));
        assert!(!script.contains(".submit("));
        assert!(!script.contains(".click("));
        assert!(!script.contains("p1363ToDer"));
    }

    #[test]
    fn passkey_script_wires_webauthn_and_guards_roblox_domain() {
        let script = build_login_init_script(&LoginPrefill {
            username: Some("ShouldNotFill".into()),
            password: Some("ShouldNotFillPw".into()),
            passkey: Some(PasskeyMaterial {
                credential_id_b64u: "cred-id-123".into(),
                key_pkcs8_b64: "AAAA".into(),
                rp_id: "roblox.com".into(),
                user_handle_b64u: "dXNlcg".into(),
                user_name: "AltPasskey".into(),
                counter: 5,
            }),
            silent_passkey: true,
        });
        assert!(!script.contains("ShouldNotFill"));
        assert!(!script.contains("ShouldNotFillPw"));
        assert!(script.contains(r#"host !== "roblox.com" && !host.endsWith(".roblox.com")"#));
        assert!(script.contains(r#"credentialIdB64u: "cred-id-123""#));
        assert!(script.contains("CredentialsContainer.prototype"));
        assert!(script.contains("p1363ToDer"));
        assert!(script.contains("isUserVerifyingPlatformAuthenticatorAvailable"));
        assert!(script.contains("counter: 5"));
        assert!(script.contains("if (pk.counter > 0) pk.counter = (pk.counter + 1) >>> 0;"));
        assert!(script.contains(r#"iframe[src*="arkose"]"#));
        assert!(script.contains(r#"notifyHost("show")"#));
        assert!(script.contains(r#"txt.includes("passkey")"#));
        assert!(!script.contains(".submit("));
    }
}
