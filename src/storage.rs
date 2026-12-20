use crate::crypto::VaultEnvelope;
use crate::models::{AppConfig, GameInfo};
use anyhow::{Context, Result};
use blake2::{Blake2s256, Digest};
use rand::RngCore;
use std::fs::{self, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub instances_dir: PathBuf,
    pub image_cache_dir: PathBuf,
    pub vault_file: PathBuf,
    pub config_file: PathBuf,
    pub recent_games_file: PathBuf,
    pub pinned_games_file: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Result<Self> {
        let data_root =
            dirs::data_dir().context("Could not resolve application data directory")?;
        let new_dir = data_root.join("romac");
        let legacy_dir = data_root.join("ram-mac");
        let paths = Self::from_base_dir(new_dir)?;
        migrate_legacy_files(&legacy_dir, &paths);
        Ok(paths)
    }

    pub fn from_base_dir(base_dir: PathBuf) -> Result<Self> {
        let instances_dir = base_dir.join("instances");
        let cache_dir = base_dir.join("cache");
        let image_cache_dir = cache_dir.join("images");

        ensure_private_dir(&base_dir)?;
        ensure_private_dir(&instances_dir)?;
        ensure_private_dir(&cache_dir)?;
        ensure_private_dir(&image_cache_dir)?;

        Ok(Self {
            vault_file: base_dir.join("vault.enc"),
            config_file: base_dir.join("config.json"),
            recent_games_file: base_dir.join("recent_games.json"),
            pinned_games_file: base_dir.join("pinned_games.json"),
            instances_dir,
            image_cache_dir,
        })
    }

    pub fn cached_image_path(&self, url: &str) -> PathBuf {
        let mut hasher = Blake2s256::new();
        hasher.update(url.as_bytes());
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{b:02x}"));
        }
        self.image_cache_dir.join(format!("{hex}.img"))
    }
}

pub fn ensure_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn replace_file(src: &Path, dst: &Path) -> Result<()> {
    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(src, dst)?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };

        let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

fn migrate_legacy_files(legacy_dir: &Path, new_paths: &AppPaths) {
    let legacy_vault = legacy_dir.join("vault.enc");
    if !new_paths.vault_file.exists() && legacy_vault.exists() {
        let pairs = [
            (legacy_vault, new_paths.vault_file.clone()),
            (legacy_dir.join("config.json"), new_paths.config_file.clone()),
            (
                legacy_dir.join("recent_games.json"),
                new_paths.recent_games_file.clone(),
            ),
            (
                legacy_dir.join("pinned_games.json"),
                new_paths.pinned_games_file.clone(),
            ),
        ];
        for (src, dst) in pairs {
            if src.exists() && !dst.exists() {
                if let Ok(bytes) = fs::read(&src) {
                    let _ = atomic_write(&dst, &bytes);
                }
            }
        }
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Target path has no parent directory"))?;
    ensure_private_dir(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");

    let mut rand_bytes = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut rand_bytes);
    let suffix: String = rand_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let tmp_path = parent.join(format!(".{file_name}.{suffix}.tmp"));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut file = opts.open(&tmp_path)?;

    let write_res = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    drop(file);

    if let Err(e) = replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

pub fn load_config(paths: &AppPaths) -> AppConfig {
    match fs::read_to_string(&paths.config_file) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config(paths: &AppPaths, config: &AppConfig) -> Result<()> {
    let json = serde_json::to_vec_pretty(config)?;
    atomic_write(&paths.config_file, &json)
}

pub fn load_vault_envelope(paths: &AppPaths) -> Result<Option<VaultEnvelope>> {
    if !paths.vault_file.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&paths.vault_file)?;
    let env: VaultEnvelope = serde_json::from_str(&raw)?;
    Ok(Some(env))
}

pub fn save_vault_envelope(paths: &AppPaths, envelope: &VaultEnvelope) -> Result<()> {
    let json = serde_json::to_vec_pretty(envelope)?;
    atomic_write(&paths.vault_file, &json)
}

pub fn load_games_list(path: &Path) -> Vec<GameInfo> {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

pub fn save_games_list(path: &Path, games: &[GameInfo]) -> Result<()> {
    let json = serde_json::to_vec_pretty(games)?;
    atomic_write(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{encrypt_vault, generate_random_key};
    use crate::models::{VaultAuthMode, VaultData};

    #[test]
    fn vault_envelope_config_roundtrip_and_strict_permissions() {
        let tmp = std::env::temp_dir().join(format!("ram_mac_storage_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let paths = AppPaths::from_base_dir(tmp.clone()).unwrap();

        #[cfg(unix)]
        {
            let dir_mode = fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }

        let cfg = AppConfig {
            bulk_launch_delay_ms: 4200,
            ..Default::default()
        };
        save_config(&paths, &cfg).unwrap();
        let loaded_cfg = load_config(&paths);
        assert_eq!(loaded_cfg.bulk_launch_delay_ms, 4200);

        // Overwrite existing file to verify atomic replacement on all platforms
        let cfg2 = AppConfig {
            bulk_launch_delay_ms: 5100,
            ..Default::default()
        };
        save_config(&paths, &cfg2).unwrap();
        assert_eq!(load_config(&paths).bulk_launch_delay_ms, 5100);

        let key = generate_random_key();
        let env = encrypt_vault(&VaultData::default(), &key, VaultAuthMode::Keychain, None).unwrap();
        save_vault_envelope(&paths, &env).unwrap();

        #[cfg(unix)]
        {
            let vault_mode = fs::metadata(&paths.vault_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(vault_mode, 0o600);
        }

        let loaded_env = load_vault_envelope(&paths).unwrap().unwrap();
        assert_eq!(loaded_env.mode, VaultAuthMode::Keychain);

        let _ = fs::remove_dir_all(&tmp);
    }
}
