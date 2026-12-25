pub mod defaults;
pub mod layout;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::RngCore;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::model::{Account, AppSettings, ProxyItem, ServerConfig};
use crate::store::defaults::{default_official_servers, default_settings, sync_official_servers};

const ENC_PREFIX: &str = "ENCv1:";

struct StoreData {
    accounts: Vec<Account>,
    servers: Vec<ServerConfig>,
    proxies: Vec<ProxyItem>,
    settings: AppSettings,
}

pub struct Store {
    data_dir: PathBuf,
    runtime_dir: PathBuf,
    vault_key: [u8; 32],
    inner: Mutex<StoreData>,
}

impl Store {
    pub fn open(base_dir: &Path) -> Result<Self, String> {
        let data_dir = base_dir.join("data");
        let runtime_dir = data_dir.join("runtime");
        fs::create_dir_all(&data_dir).map_err(|e| format!("tạo data/: {}", e))?;
        fs::create_dir_all(&runtime_dir).map_err(|e| format!("tạo runtime/: {}", e))?;

        let vault_key = load_or_create_vault_key(&data_dir)?;

        let mut servers: Vec<ServerConfig> =
            read_json_file(&data_dir.join("servers.json")).unwrap_or_else(default_official_servers);
        let srv_dirty = sync_official_servers(&mut servers);

        let mut settings: AppSettings =
            read_json_file(&data_dir.join("settings.json")).unwrap_or_else(default_settings);
        settings.normalize();

        let proxies: Vec<ProxyItem> =
            read_json_file(&data_dir.join("proxies.json")).unwrap_or_default();

        let mut accounts: Vec<Account> =
            read_json_file(&data_dir.join("accounts.json")).unwrap_or_default();
        for a in &mut accounts {
            a.password = decrypt_secret(&vault_key, &a.password);
        }

        let store = Self {
            data_dir,
            runtime_dir,
            vault_key,
            inner: Mutex::new(StoreData {
                accounts,
                servers,
                proxies,
                settings,
            }),
        };
        if srv_dirty || !store.data_dir.join("servers.json").exists() {
            store.save_servers()?;
        }
        if !store.data_dir.join("settings.json").exists() {
            store.save_settings_disk()?;
        }
        Ok(store)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn runtime_dir(&self) -> &Path {
        &self.runtime_dir
    }

    pub fn get_servers(&self) -> Vec<ServerConfig> {
        self.inner.lock().unwrap().servers.clone()
    }

    pub fn get_server(&self, id: &str) -> Option<ServerConfig> {
        self.inner
            .lock()
            .unwrap()
            .servers
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(id))
            .cloned()
    }

    pub fn get_settings(&self) -> AppSettings {
        self.inner.lock().unwrap().settings.clone()
    }

    pub fn save_settings(&self, mut next: AppSettings) -> Result<AppSettings, String> {
        next.normalize();
        {
            self.inner.lock().unwrap().settings = next.clone();
        }
        self.save_settings_disk()?;
        Ok(next)
    }

    pub fn get_accounts(&self) -> Vec<Account> {
        self.inner.lock().unwrap().accounts.clone()
    }

    pub fn get_account(&self, id: &str) -> Option<Account> {
        self.inner
            .lock()
            .unwrap()
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
    }

    pub fn upsert_account(&self, mut acc: Account) -> Result<Account, String> {
        acc.username = acc.username.trim().to_string();
        if acc.username.is_empty() {
            return Err("tên đăng nhập trống".into());
        }
        if acc.id.trim().is_empty() {
            acc.id = gen_id("acc");
        }
        if !matches!(acc.role.as_str(), "worker" | "vip" | "scout") {
            acc.role = "worker".into();
        }
        {
            let mut g = self.inner.lock().unwrap();
            if let Some(ex) = g.accounts.iter_mut().find(|a| a.id == acc.id) {
                if acc.password.is_empty() {
                    acc.password = ex.password.clone();
                }
                *ex = acc.clone();
            } else if let Some(ex) = g
                .accounts
                .iter_mut()
                .find(|a| a.username.eq_ignore_ascii_case(&acc.username) && a.server_id.eq_ignore_ascii_case(&acc.server_id))
            {
                acc.id = ex.id.clone();
                if acc.password.is_empty() {
                    acc.password = ex.password.clone();
                }
                *ex = acc.clone();
            } else {
                g.accounts.push(acc.clone());
            }
        }
        self.save_accounts_disk()?;
        Ok(acc)
    }

    pub fn delete_accounts(&self, ids: &[String]) -> Result<usize, String> {
        let removed = {
            let mut g = self.inner.lock().unwrap();
            let before = g.accounts.len();
            g.accounts.retain(|a| !ids.contains(&a.id));
            before - g.accounts.len()
        };
        if removed > 0 {
            self.save_accounts_disk()?;
        }
        Ok(removed)
    }

    pub fn set_accounts_role(&self, ids: &[String], role: &str) -> Result<usize, String> {
        let r = if matches!(role, "worker" | "vip" | "scout") { role } else { "worker" };
        let mut changed = 0;
        {
            let mut g = self.inner.lock().unwrap();
            for a in &mut g.accounts {
                if ids.contains(&a.id) {
                    a.role = r.to_string();
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.save_accounts_disk()?;
        }
        Ok(changed)
    }

    pub fn get_proxies(&self) -> Vec<ProxyItem> {
        self.inner.lock().unwrap().proxies.clone()
    }

    pub fn save_proxies(&self, proxies: Vec<ProxyItem>) -> Result<(), String> {
        {
            self.inner.lock().unwrap().proxies = proxies;
        }
        let copy = self.inner.lock().unwrap().proxies.clone();
        write_json_atomic(&self.data_dir.join("proxies.json"), &copy)
    }

    fn save_servers(&self) -> Result<(), String> {
        let copy = self.inner.lock().unwrap().servers.clone();
        write_json_atomic(&self.data_dir.join("servers.json"), &copy)
    }

    fn save_settings_disk(&self) -> Result<(), String> {
        let copy = self.inner.lock().unwrap().settings.clone();
        write_json_atomic(&self.data_dir.join("settings.json"), &copy)
    }

    fn save_accounts_disk(&self) -> Result<(), String> {
        let mut copy = self.inner.lock().unwrap().accounts.clone();
        for a in &mut copy {
            a.password = encrypt_secret(&self.vault_key, &a.password);
        }
        write_json_atomic(&self.data_dir.join("accounts.json"), &copy)
    }
}

pub fn gen_id(prefix: &str) -> String {
    let mut bytes = [0u8; 6];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(12);
    for b in bytes {
        hex.push_str(&format!("{:02x}", b));
    }
    format!("{}_{}", prefix, hex)
}

fn load_or_create_vault_key(data_dir: &Path) -> Result<[u8; 32], String> {
    let key_path = data_dir.join(".vault.key");
    if let Ok(raw) = fs::read_to_string(&key_path) {
        if let Ok(dec) = B64.decode(raw.trim()) {
            if dec.len() == 32 {
                let mut k = [0u8; 32];
                k.copy_from_slice(&dec);
                return Ok(k);
            }
        }
    }
    let mut k = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut k);
    let enc = B64.encode(k);
    fs::write(&key_path, enc.as_bytes()).map_err(|e| format!("ghi .vault.key: {}", e))?;
    Ok(k)
}

fn encrypt_secret(key: &[u8; 32], plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(ENC_PREFIX) {
        return plain.to_string();
    }
    let cipher = Aes256Gcm::new(key.into());
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    if let Ok(ct) = cipher.encrypt(nonce, plain.as_bytes()) {
        let mut out = Vec::with_capacity(12 + ct.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ct);
        return format!("{}{}", ENC_PREFIX, B64.encode(out));
    }
    plain.to_string()
}

fn decrypt_secret(key: &[u8; 32], stored: &str) -> String {
    let Some(rest) = stored.strip_prefix(ENC_PREFIX) else {
        return stored.to_string();
    };
    let Ok(raw) = B64.decode(rest.trim()) else {
        return String::new();
    };
    if raw.len() < 13 {
        return String::new();
    }
    let cipher = Aes256Gcm::new(key.into());
    let nonce = Nonce::from_slice(&raw[..12]);
    cipher
        .decrypt(nonce, &raw[12..])
        .ok()
        .and_then(|v| String::from_utf8(v).ok())
        .unwrap_or_default()
}

fn read_json_file<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = fs::read(path).ok()?;
    let trimmed = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
    serde_json::from_slice(trimmed).ok()
}

fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(val).map_err(|e| format!("serialize: {}", e))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, &bytes).map_err(|e| format!("ghi {}: {}", tmp.display(), e))?;
    for _ in 0..4 {
        if fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(path);
        if fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    fs::write(path, &bytes).map_err(|e| format!("ghi {}: {}", path.display(), e))?;
    let _ = fs::remove_file(&tmp);
    Ok(())
}
