use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

use crate::did;
use crate::error::{Error, Result};
use crate::manifest;

/// Локальный узел: ключ, манифесты и блобы в одном каталоге.
/// Раскладка совпадает с пилотным узлом на Python, чтобы данные были общими.
pub struct Node {
    home: PathBuf,
}

impl Node {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn default_home() -> PathBuf {
        let base = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join(".afm")
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn init(&self) -> Result<String> {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(|error| Error::Msg(format!("random: {error}")))?;
        self.init_with_seed(seed)
    }

    pub fn init_with_seed(&self, seed: [u8; 32]) -> Result<String> {
        std::fs::create_dir_all(self.home.join("keys"))?;
        std::fs::create_dir_all(self.home.join("manifests"))?;
        std::fs::create_dir_all(self.home.join("blobs"))?;
        let key_path = self.home.join("keys").join("author.ed25519");
        if !key_path.exists() {
            std::fs::write(&key_path, format!("{}\n", hex::encode(seed)))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600));
            }
        }
        let key = self.load_key()?;
        let did_text = did::did_from_key(&key.verifying_key());
        let config = json!({"afm": "0.1", "did": &did_text});
        std::fs::write(
            self.home.join("config.json"),
            serde_json::to_string_pretty(&config)? + "\n",
        )?;
        Ok(did_text)
    }

    pub fn load_key(&self) -> Result<SigningKey> {
        let text = std::fs::read_to_string(self.home.join("keys").join("author.ed25519"))?;
        let bytes =
            hex::decode(text.trim()).map_err(|error| Error::Msg(format!("hex ключа: {error}")))?;
        if bytes.len() != 32 {
            return Err(Error::Msg("ключ должен быть 32 байта".into()));
        }
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&bytes);
        Ok(SigningKey::from_bytes(&seed))
    }

    pub fn did(&self) -> Result<String> {
        let text = std::fs::read_to_string(self.home.join("config.json"))?;
        let value: Value = serde_json::from_str(&text)?;
        value
            .get("did")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Error::Msg("в config.json нет поля did".into()))
    }

    pub fn save_manifest(&self, manifest: &Value) -> Result<String> {
        let cid = manifest::verify(manifest)?;
        std::fs::create_dir_all(self.home.join("manifests"))?;
        std::fs::write(
            self.home.join("manifests").join(format!("{cid}.json")),
            serde_json::to_string_pretty(manifest)? + "\n",
        )?;
        Ok(cid)
    }

    pub fn save_blob(&self, artifact: &str, data: &[u8]) -> Result<()> {
        std::fs::create_dir_all(self.home.join("blobs"))?;
        std::fs::write(
            self.home.join("blobs").join(format!("{artifact}.bin")),
            data,
        )?;
        Ok(())
    }

    pub fn blob_path(&self, artifact: &str) -> PathBuf {
        self.home.join("blobs").join(format!("{artifact}.bin"))
    }

    pub fn load_manifest(&self, cid: &str) -> Result<Value> {
        let text =
            std::fs::read_to_string(self.home.join("manifests").join(format!("{cid}.json")))?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn load_blob(&self, artifact: &str) -> Result<Vec<u8>> {
        Ok(std::fs::read(self.blob_path(artifact))?)
    }

    pub fn blob_exists(&self, artifact: &str) -> bool {
        self.blob_path(artifact).exists()
    }

    pub fn list(&self) -> Result<Vec<Value>> {
        let dir = self.home.join("manifests");
        let mut items = Vec::new();
        if !dir.exists() {
            return Ok(items);
        }
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let text = std::fs::read_to_string(&path)?;
            let value: Value = serde_json::from_str(&text)?;
            if manifest::verify(&value).is_ok() {
                items.push(value);
            }
        }
        items.sort_by_key(|value| {
            value
                .get("created_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        });
        items.reverse();
        Ok(items)
    }
}
