use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;
use zeroize::Zeroize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyMaterial {
    pub credential_id_b64u: String,
    pub key_pkcs8_b64: String,
    pub rp_id: String,
    pub user_handle_b64u: String,
    pub user_name: String,
    pub counter: u32,
}

impl Zeroize for PasskeyMaterial {
    fn zeroize(&mut self) {
        self.credential_id_b64u.zeroize();
        self.key_pkcs8_b64.zeroize();
        self.rp_id.zeroize();
        self.user_handle_b64u.zeroize();
        self.user_name.zeroize();
        self.counter = 0;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedBulkCredential {
    pub label: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub passkey: Option<PasskeyMaterial>,
}

impl Zeroize for ImportedBulkCredential {
    fn zeroize(&mut self) {
        if let Some(p) = &mut self.password {
            p.zeroize();
        }
        if let Some(pk) = &mut self.passkey {
            pk.zeroize();
        }
    }
}

fn is_roblox_domain(host: &str) -> bool {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    h == "roblox.com" || h.ends_with(".roblox.com")
}

fn is_roblox_uri(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        return parsed.host_str().is_some_and(is_roblox_domain);
    }
    // Handle bare host/path URIs in Bitwarden like "roblox.com" or "www.roblox.com/login"
    if let Ok(parsed) = Url::parse(&format!("https://{trimmed}")) {
        return parsed.host_str().is_some_and(is_roblox_domain);
    }
    false
}

fn decode_flexible_b64(raw: &str) -> Result<Vec<u8>> {
    let cleaned: String = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("");
    let compact: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        bail!("Empty base64 value");
    }
    let unpadded = compact.trim_end_matches('=');
    URL_SAFE_NO_PAD
        .decode(unpadded)
        .or_else(|_| URL_SAFE.decode(&compact))
        .or_else(|_| STANDARD.decode(&compact))
        .or_else(|_| {
            // Standard unpadded fallback
            let mut padded = unpadded.to_string();
            while padded.len() % 4 != 0 {
                padded.push('=');
            }
            STANDARD.decode(&padded)
        })
        .context("Failed to decode base64/base64url bytes")
}

fn decode_uuid_hex(raw: &str) -> Option<Vec<u8>> {
    let s = raw.trim();
    if s.len() != 36 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
        return None;
    }
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(16);
    for i in (0..32).step_by(2) {
        let byte = u8::from_str_radix(&hex[i..i + 2], 16).ok()?;
        out.push(byte);
    }
    Some(out)
}

fn decode_bitwarden_credential_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Passkey credentialId is empty");
    }
    let raw_bytes = if let Some(rest) = trimmed.strip_prefix("b64.") {
        decode_flexible_b64(rest)?
    } else if let Some(uuid_bytes) = decode_uuid_hex(trimmed) {
        uuid_bytes
    } else {
        decode_flexible_b64(trimmed)?
    };
    if raw_bytes.is_empty() {
        bail!("Decoded credentialId is empty");
    }
    Ok(URL_SAFE_NO_PAD.encode(raw_bytes))
}

fn parse_counter(val: Option<&Value>) -> u32 {
    match val {
        Some(Value::Number(n)) => n.as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<u32>().unwrap_or(0),
        _ => 0,
    }
}

fn looks_encrypted_string(s: &str) -> bool {
    let t = s.trim();
    t.starts_with("2.") && t.contains('|')
}

pub fn parse_bitwarden_json(raw: &str) -> Result<Vec<ImportedBulkCredential>> {
    let root: Value = serde_json::from_str(raw.trim())
        .context("Invalid JSON — expected an unencrypted Bitwarden .json export")?;

    if root.get("encrypted").and_then(|v| v.as_bool()) == Some(true) {
        bail!(
            "Encrypted Bitwarden exports cannot be read. Export as unencrypted .json from Bitwarden, import it here, then delete the file."
        );
    }

    let items = root
        .get("items")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow::anyhow!("Bitwarden JSON is missing the \"items\" array"))?;

    let mut out = Vec::new();
    for item in items {
        // Bitwarden item type 1 = Login
        if item.get("type").and_then(|v| v.as_u64()) != Some(1) {
            continue;
        }
        let Some(login) = item.get("login").and_then(|v| v.as_object()) else {
            continue;
        };

        let mut roblox_passkey: Option<PasskeyMaterial> = None;
        if let Some(fido_list) = login.get("fido2Credentials").and_then(|v| v.as_array()) {
            for cred in fido_list {
                let rp_id = cred
                    .get("rpId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !is_roblox_domain(rp_id) {
                    continue;
                }
                let cred_id_raw = cred
                    .get("credentialId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let key_val_raw = cred.get("keyValue").and_then(|v| v.as_str()).unwrap_or("");
                if looks_encrypted_string(key_val_raw) {
                    bail!(
                        "Encrypted Bitwarden passkey detected. Export as unencrypted .json from Bitwarden, import it here, then delete the file."
                    );
                }
                let credential_id_b64u = decode_bitwarden_credential_id(cred_id_raw)?;
                let mut key_der = decode_flexible_b64(key_val_raw)?;
                if key_der.is_empty() {
                    bail!("Bitwarden passkey keyValue is empty");
                }
                let key_pkcs8_b64 = STANDARD.encode(&key_der);
                key_der.zeroize();

                let user_handle_raw = cred
                    .get("userHandle")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let user_handle_b64u = if user_handle_raw.trim().is_empty() {
                    String::new()
                } else {
                    URL_SAFE_NO_PAD.encode(decode_flexible_b64(user_handle_raw)?)
                };

                let user_name = cred
                    .get("userName")
                    .or_else(|| cred.get("userDisplayName"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();

                let counter = parse_counter(cred.get("counter"));
                roblox_passkey = Some(PasskeyMaterial {
                    credential_id_b64u,
                    key_pkcs8_b64,
                    rp_id: rp_id.to_ascii_lowercase(),
                    user_handle_b64u,
                    user_name,
                    counter,
                });
                break;
            }
        }

        let has_roblox_uri = login
            .get("uris")
            .and_then(|v| v.as_array())
            .is_some_and(|uris| {
                uris.iter().any(|u| {
                    u.get("uri")
                        .and_then(|v| v.as_str())
                        .is_some_and(is_roblox_uri)
                })
            });

        if roblox_passkey.is_none() && !has_roblox_uri {
            continue;
        }

        let username = login
            .get("username")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let password = login
            .get("password")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().filter(|c| *c != '\r' && *c != '\n').collect::<String>())
            .filter(|s| !s.is_empty());

        if let Some(ref pw) = password {
            if looks_encrypted_string(pw) {
                bail!(
                    "Encrypted Bitwarden export detected. Export as unencrypted .json from Bitwarden, import it here, then delete the file."
                );
            }
        }

        if roblox_passkey.is_none() && (username.is_none() || password.is_none()) {
            continue;
        }

        let item_name = item
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let label = username
            .as_deref()
            .or_else(|| {
                roblox_passkey
                    .as_ref()
                    .map(|p| p.user_name.as_str())
                    .filter(|s| !s.is_empty())
            })
            .or(item_name)
            .unwrap_or("Roblox Account")
            .to_string();

        out.push(ImportedBulkCredential {
            label,
            username,
            password,
            passkey: roblox_passkey,
        });
    }

    if out.is_empty() {
        bail!("No Roblox login or passkey items found in Bitwarden JSON export.");
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uuid_and_b64_passkeys_plus_password_only_and_filters_other_sites() {
        let pk_bytes = b"dummy-pkcs8-key-bytes-for-test";
        let pk_b64u = URL_SAFE_NO_PAD.encode(pk_bytes);
        let pk_b64 = STANDARD.encode(pk_bytes);
        let cred_raw = b"1234567890abcdef";
        let cred_b64u = URL_SAFE_NO_PAD.encode(cred_raw);
        let uh_b64u = URL_SAFE_NO_PAD.encode(b"user-handle-1");

        let json = format!(
            r#"{{
              "encrypted": false,
              "items": [
                {{
                  "type": 1,
                  "name": "Roblox Alt 1 (UUID)",
                  "login": {{
                    "username": "AltOne",
                    "password": null,
                    "uris": [{{ "uri": "https://www.roblox.com/login" }}],
                    "fido2Credentials": [
                      {{
                        "credentialId": "a2e10494-af23-400c-8146-23234e1830ed",
                        "keyValue": "{pk_b64u}",
                        "rpId": "roblox.com",
                        "userHandle": "{uh_b64u}",
                        "userName": "AltOne",
                        "counter": "7"
                      }}
                    ]
                  }}
                }},
                {{
                  "type": 1,
                  "name": "Roblox Alt 2 (b64.)",
                  "login": {{
                    "username": "AltTwo",
                    "password": "Secret:Password",
                    "uris": [],
                    "fido2Credentials": [
                      {{
                        "credentialId": "b64.{cred_b64u}",
                        "keyValue": "{pk_b64}",
                        "rpId": "www.roblox.com",
                        "userHandle": "{uh_b64u}",
                        "userName": "AltTwo",
                        "counter": 3
                      }}
                    ]
                  }}
                }},
                {{
                  "type": 1,
                  "name": "Roblox Password Only",
                  "login": {{
                    "username": "AltThree",
                    "password": "OnlyPassword",
                    "uris": [{{ "uri": "roblox.com" }}]
                  }}
                }},
                {{
                  "type": 1,
                  "name": "GitHub",
                  "login": {{
                    "username": "notroblox",
                    "password": "pw",
                    "uris": [{{ "uri": "https://github.com" }}]
                  }}
                }},
                {{
                  "type": 2,
                  "name": "Secure Note",
                  "notes": "ignored"
                }}
              ]
            }}"#
        );

        let parsed = parse_bitwarden_json(&json).unwrap();
        assert_eq!(parsed.len(), 3);

        // Item 1: UUID credentialId decoded to 16 raw bytes, string counter parsed
        let pk1 = parsed[0].passkey.as_ref().unwrap();
        assert_eq!(parsed[0].label, "AltOne");
        assert_eq!(pk1.rp_id, "roblox.com");
        assert_eq!(pk1.counter, 7);
        assert_eq!(URL_SAFE_NO_PAD.decode(&pk1.credential_id_b64u).unwrap().len(), 16);
        assert_eq!(pk1.key_pkcs8_b64, pk_b64);
        assert_eq!(pk1.user_handle_b64u, uh_b64u);

        // Item 2: b64. prefix stripped, integer counter parsed, password retained
        let pk2 = parsed[1].passkey.as_ref().unwrap();
        assert_eq!(parsed[1].password.as_deref(), Some("Secret:Password"));
        assert_eq!(pk2.credential_id_b64u, cred_b64u);
        assert_eq!(pk2.counter, 3);
        assert_eq!(pk2.rp_id, "www.roblox.com");

        // Item 3: password-only Roblox item
        assert!(parsed[2].passkey.is_none());
        assert_eq!(parsed[2].username.as_deref(), Some("AltThree"));
        assert_eq!(parsed[2].password.as_deref(), Some("OnlyPassword"));
    }

    #[test]
    fn rejects_encrypted_bitwarden_exports() {
        let encrypted_flag = r#"{ "encrypted": true, "items": [] }"#;
        let err = parse_bitwarden_json(encrypted_flag).unwrap_err().to_string();
        assert!(err.to_lowercase().contains("unencrypted"));

        let enc_field = r#"{
          "encrypted": false,
          "items": [{
            "type": 1,
            "name": "Roblox",
            "login": {
              "username": "Alt",
              "fido2Credentials": [{
                "credentialId": "a2e10494-af23-400c-8146-23234e1830ed",
                "keyValue": "2.abc|def|ghi",
                "rpId": "roblox.com"
              }]
            }
          }]
        }"#;
        let err2 = parse_bitwarden_json(enc_field).unwrap_err().to_string();
        assert!(err2.to_lowercase().contains("unencrypted"));
    }
}
