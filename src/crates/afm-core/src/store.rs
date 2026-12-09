use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Потоковая запись блоба: данные идут в `.part` и переименовываются после проверки размера.
pub struct BlobStream {
    part: PathBuf,
    blobs: PathBuf,
    file: Option<File>,
    written: u64,
    limit: u64,
    finished: bool,
}

impl BlobStream {
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Проверяет размер, сбрасывает на диск и переименовывает часть в `blobs/<artifact>.bin`.
    pub fn finish(mut self, artifact: &str) -> Result<()> {
        if self.written != self.limit {
            return Err(Error::Msg(format!(
                "размер блоба не совпал: записано {} из {}",
                self.written, self.limit
            )));
        }
        if let Some(file) = self.file.as_mut() {
            file.sync_all()?;
        }
        self.file = None;
        let target = self.blobs.join(format!("{artifact}.bin"));
        if target.exists() {
            fs::remove_file(&target)?;
        }
        fs::rename(&self.part, &target)?;
        self.finished = true;
        Ok(())
    }
}

impl Write for BlobStream {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.written + data.len() as u64 > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "блоб больше объявленного размера",
            ));
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("поток закрыт"))?;
        let count = file.write(data)?;
        self.written += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for BlobStream {
    fn drop(&mut self) {
        if !self.finished {
            self.file = None;
            let _ = fs::remove_file(&self.part);
        }
    }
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

    /// Открывает поток для записи блоба известного размера во временный `.part`.
    pub fn blob_stream(&self, size: u64) -> Result<BlobStream> {
        let blobs = self.home.join("blobs");
        fs::create_dir_all(&blobs)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|item| item.as_nanos())
            .unwrap_or(0);
        let part = blobs.join(format!(".upload-{}-{stamp}.part", std::process::id()));
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&part)?;
        Ok(BlobStream {
            part,
            blobs,
            file: Some(file),
            written: 0,
            limit: size,
            finished: false,
        })
    }

    /// Читает ровно `size` байт из источника и сохраняет блоб без буфера на весь файл.
    pub fn save_blob_from<R: Read>(&self, artifact: &str, size: u64, reader: &mut R) -> Result<()> {
        let mut stream = self.blob_stream(size)?;
        let mut buffer = [0u8; 65_536];
        let mut total = 0u64;
        loop {
            let count = reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            if total + count as u64 > size {
                return Err(Error::Msg("источник больше объявленного размера".into()));
            }
            stream.write_all(&buffer[..count])?;
            total += count as u64;
        }
        if total != size {
            return Err(Error::Msg(format!("прочитано {total} из {size} байт")));
        }
        stream.finish(artifact)
    }

    /// Переносит готовый файл в `blobs/<artifact>.bin` без чтения его в память.
    pub fn save_blob_file(&self, source: &Path, artifact: &str) -> Result<()> {
        fs::create_dir_all(self.home.join("blobs"))?;
        let target = self.blob_path(artifact);
        if target.exists() {
            fs::remove_file(&target)?;
        }
        if fs::rename(source, &target).is_err() {
            fs::copy(source, &target)?;
            fs::remove_file(source)?;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_home(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|item| item.as_nanos())
            .unwrap_or(0);
        let count = COUNTER.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "afm-store-{}-{tag}-{stamp}-{count}",
            std::process::id()
        ))
    }

    fn has_parts(home: &Path) -> bool {
        let dir = home.join("blobs");
        match fs::read_dir(dir) {
            Ok(items) => items
                .filter_map(|item| item.ok())
                .any(|item| item.file_name().to_string_lossy().ends_with(".part")),
            Err(_) => false,
        }
    }

    #[test]
    fn streaming_blob_roundtrip() {
        let home = temp_home("roundtrip");
        let node = Node::new(&home);
        let data: Vec<u8> = (0..300_000).map(|index| (index % 251) as u8).collect();
        let mut reader = Cursor::new(data.clone());
        node.save_blob_from("testcid", data.len() as u64, &mut reader)
            .unwrap();
        assert_eq!(node.load_blob("testcid").unwrap(), data);
        assert!(!has_parts(&home));
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn streaming_blob_rejects_short_source() {
        let home = temp_home("short");
        let node = Node::new(&home);
        let mut reader = Cursor::new(vec![1u8; 10]);
        assert!(node.save_blob_from("shortcid", 20, &mut reader).is_err());
        assert!(!node.blob_exists("shortcid"));
        assert!(!has_parts(&home));
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn streaming_blob_rejects_extra_bytes() {
        let home = temp_home("extra");
        let node = Node::new(&home);
        let mut reader = Cursor::new(vec![1u8; 10]);
        assert!(node.save_blob_from("extracid", 5, &mut reader).is_err());
        assert!(!node.blob_exists("extracid"));
        assert!(!has_parts(&home));
        let _ = fs::remove_dir_all(home);
    }
}
