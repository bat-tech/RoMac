use crate::models::{VaultAuthMode, VaultData};
use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

const KEYCHAIN_SERVICE: &str = "com.ram-mac.vault";
const KEYCHAIN_USER: &str = "vault-master-key";
const VAULT_VERSION_V1: u32 = 1;
const VAULT_VERSION: u32 = 2;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("Incorrect master password")]
    WrongPassword,
    #[error("System credential store unavailable: {0}")]
    KeychainUnavailable(String),
    #[error("Vault file is corrupted: {0}")]
    CorruptedVault(String),
    #[error("Encryption failed: {0}")]
    EncryptionFailed(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEnvelope {
    pub version: u32,
    pub mode: VaultAuthMode,
    pub salt_b64: Option<String>,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

pub fn generate_random_key() -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    rand::thread_rng().fill_bytes(&mut *key);
    key
}

pub fn generate_salt() -> [u8; 16] {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    salt
}

fn derive_key_with_params(
    password: &str,
    salt: &[u8],
    m_cost_kib: u32,
    t_cost: u32,
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    let params = Params::new(m_cost_kib, t_cost, 1, Some(32))
        .map_err(|e| CryptoError::EncryptionFailed(e.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|e| CryptoError::EncryptionFailed(e.to_string()))?;
    Ok(key)
}

pub fn derive_key_from_password(
    password: &str,
    salt: &[u8],
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    derive_key_with_params(password, salt, 64 * 1024, 3)
}

fn envelope_aad(version: u32, mode: VaultAuthMode, salt_b64: Option<&str>) -> Vec<u8> {
    format!(
        "ram-mac:vault:v{version}:{mode:?}:{}",
        salt_b64.unwrap_or("")
    )
    .into_bytes()
}

pub fn encrypt_vault(
    data: &VaultData,
    key: &[u8; 32],
    mode: VaultAuthMode,
    salt: Option<&[u8]>,
) -> Result<VaultEnvelope, CryptoError> {
    let mut plaintext =
        serde_json::to_vec(data).map_err(|e| CryptoError::EncryptionFailed(e.to_string()))?;

    let cipher =
        Aes256Gcm::new_from_slice(key).map_err(|e| CryptoError::EncryptionFailed(e.to_string()))?;

    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let salt_b64 = salt.map(|s| B64.encode(s));
    let aad = envelope_aad(VAULT_VERSION, mode, salt_b64.as_deref());

    let encrypt_res = cipher.encrypt(
        nonce,
        Payload {
            msg: plaintext.as_ref(),
            aad: &aad,
        },
    );
    plaintext.zeroize();
    let ciphertext = encrypt_res.map_err(|e| CryptoError::EncryptionFailed(e.to_string()))?;

    Ok(VaultEnvelope {
        version: VAULT_VERSION,
        mode,
        salt_b64,
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(ciphertext),
    })
}

pub fn decrypt_vault(envelope: &VaultEnvelope, key: &[u8; 32]) -> Result<VaultData, CryptoError> {
    if envelope.version != VAULT_VERSION && envelope.version != VAULT_VERSION_V1 {
        return Err(CryptoError::CorruptedVault(format!(
            "Unsupported vault version {}",
            envelope.version
        )));
    }

    let nonce_bytes = B64
        .decode(&envelope.nonce_b64)
        .map_err(|e| CryptoError::CorruptedVault(e.to_string()))?;
    if nonce_bytes.len() != 12 {
        return Err(CryptoError::CorruptedVault("Invalid nonce length".into()));
    }

    let ciphertext = B64
        .decode(&envelope.ciphertext_b64)
        .map_err(|e| CryptoError::CorruptedVault(e.to_string()))?;

    let cipher =
        Aes256Gcm::new_from_slice(key).map_err(|e| CryptoError::EncryptionFailed(e.to_string()))?;
    let nonce = Nonce::from_slice(&nonce_bytes);

    let aad = if envelope.version >= VAULT_VERSION {
        envelope_aad(envelope.version, envelope.mode, envelope.salt_b64.as_deref())
    } else {
        Vec::new()
    };

    let mut plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext.as_ref(),
                aad: &aad,
            },
        )
        .map_err(|_| match envelope.mode {
            VaultAuthMode::Password => CryptoError::WrongPassword,
            VaultAuthMode::Keychain => {
                CryptoError::CorruptedVault("Keychain key failed to decrypt vault".into())
            }
        })?;

    let parsed = serde_json::from_slice(&plaintext)
        .map_err(|e| CryptoError::CorruptedVault(e.to_string()));
    plaintext.zeroize();
    parsed
}

pub fn decrypt_vault_with_password(
    envelope: &VaultEnvelope,
    password: &str,
) -> Result<(VaultData, Zeroizing<[u8; 32]>, Vec<u8>), CryptoError> {
    let salt_b64 = envelope
        .salt_b64
        .as_deref()
        .ok_or_else(|| CryptoError::CorruptedVault("Missing Argon2 salt".into()))?;
    let salt = B64
        .decode(salt_b64)
        .map_err(|e| CryptoError::CorruptedVault(e.to_string()))?;

    let key = if envelope.version == VAULT_VERSION_V1 {
        derive_key_with_params(password, &salt, 19 * 1024, 2)?
    } else {
        derive_key_from_password(password, &salt)?
    };
    let data = decrypt_vault(envelope, &key)?;
    Ok((data, key, salt))
}

pub fn get_or_create_keychain_key() -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
        .map_err(|e| CryptoError::KeychainUnavailable(e.to_string()))?;

    match entry.get_password() {
        Ok(mut encoded) => {
            let decode_res = B64.decode(encoded.trim());
            encoded.zeroize();
            let mut bytes = decode_res
                .map_err(|e| CryptoError::KeychainUnavailable(format!("Invalid key format: {e}")))?;
            if bytes.len() != 32 {
                bytes.zeroize();
                return Err(CryptoError::KeychainUnavailable(
                    "Stored Keychain key has unexpected length".into(),
                ));
            }
            let mut key = Zeroizing::new([0u8; 32]);
            key.copy_from_slice(&bytes);
            bytes.zeroize();
            Ok(key)
        }
        Err(keyring::Error::NoEntry) => {
            let key = generate_random_key();
            let mut encoded = B64.encode(&*key);
            let res = entry.set_password(&encoded);
            encoded.zeroize();
            res.map_err(|e| CryptoError::KeychainUnavailable(e.to_string()))?;
            Ok(key)
        }
        Err(e) => Err(CryptoError::KeychainUnavailable(e.to_string())),
    }
}

pub fn delete_keychain_key() -> Result<(), CryptoError> {
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER)
        .map_err(|e| CryptoError::KeychainUnavailable(e.to_string()))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(CryptoError::KeychainUnavailable(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Account;
    use chrono::Utc;

    fn sample_vault() -> VaultData {
        VaultData {
            accounts: vec![Account {
                id: "12345".into(),
                username: "test_user".into(),
                display_name: "TestUser".into(),
                alias: "Main".into(),
                group: "Default".into(),
                description: "notes".into(),
                cookie: "_|WARNING:-DO-NOT-SHARE-THIS|--abc".into(),
                added_at: Utc::now(),
                last_used_at: None,
                last_validated_at: None,
                cookie_valid: true,
                auto_relaunch: false,
                avatar_url: None,
                passkey: None,
            }],
        }
    }

    #[test]
    fn aes_gcm_keychain_roundtrip_and_aad_tamper_rejected() {
        let vault = sample_vault();
        let key = generate_random_key();
        let mut env = encrypt_vault(&vault, &key, VaultAuthMode::Keychain, None).unwrap();
        assert_eq!(env.version, VAULT_VERSION);

        let decoded = decrypt_vault(&env, &key).unwrap();
        assert_eq!(decoded.accounts.len(), 1);
        assert_eq!(decoded.accounts[0].cookie, vault.accounts[0].cookie);

        // Tampering with unencrypted metadata (mode or salt) must fail AAD authentication
        env.mode = VaultAuthMode::Password;
        assert!(decrypt_vault(&env, &key).is_err());
    }

    #[test]
    fn argon2_password_roundtrip_and_wrong_password_rejected() {
        let vault = sample_vault();
        let salt = generate_salt();
        let key = derive_key_from_password("s3cr3t-pass!", &salt).unwrap();
        let env = encrypt_vault(&vault, &key, VaultAuthMode::Password, Some(&salt)).unwrap();

        let (decoded, _, _) = decrypt_vault_with_password(&env, "s3cr3t-pass!").unwrap();
        assert_eq!(decoded.accounts[0].username, "test_user");

        let err = decrypt_vault_with_password(&env, "wrong-pass").unwrap_err();
        assert!(matches!(err, CryptoError::WrongPassword));
    }

    #[test]
    fn v1_vault_backward_compat_decrypt() {
        let vault = sample_vault();
        let salt = generate_salt();
        let key = derive_key_with_params("legacy-pass-123", &salt, 19 * 1024, 2).unwrap();
        let plaintext = serde_json::to_vec(&vault).unwrap();
        let cipher = Aes256Gcm::new_from_slice(&*key).unwrap();
        let nonce_bytes = [7u8; 12];
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_ref())
            .unwrap();

        let legacy_env = VaultEnvelope {
            version: VAULT_VERSION_V1,
            mode: VaultAuthMode::Password,
            salt_b64: Some(B64.encode(salt)),
            nonce_b64: B64.encode(nonce_bytes),
            ciphertext_b64: B64.encode(ciphertext),
        };
        let (decoded, _, _) = decrypt_vault_with_password(&legacy_env, "legacy-pass-123").unwrap();
        assert_eq!(decoded.accounts[0].id, "12345");
    }

    #[test]
    fn corrupted_ciphertext_rejected() {
        let vault = sample_vault();
        let key = generate_random_key();
        let mut env = encrypt_vault(&vault, &key, VaultAuthMode::Keychain, None).unwrap();
        env.ciphertext_b64 = B64.encode(b"tampered-bytes");
        let err = decrypt_vault(&env, &key).unwrap_err();
        assert!(matches!(err, CryptoError::CorruptedVault(_)));
    }
}
