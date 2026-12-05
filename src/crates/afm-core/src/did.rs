use ed25519_dalek::VerifyingKey;

use crate::error::{Error, Result};

pub fn did_from_key(key: &VerifyingKey) -> String {
    let mut bytes = Vec::with_capacity(34);
    bytes.extend_from_slice(&[0xed, 0x01]);
    bytes.extend_from_slice(key.as_bytes());
    format!("did:key:z{}", bs58::encode(bytes).into_string())
}

pub fn key_from_did(did: &str) -> Result<VerifyingKey> {
    let rest = did
        .strip_prefix("did:key:z")
        .ok_or_else(|| Error::Msg("поддерживается только did:key".into()))?;
    let bytes = bs58::decode(rest)
        .into_vec()
        .map_err(|error| Error::Msg(format!("base58: {error}")))?;
    if bytes.len() != 34 || bytes[0] != 0xed || bytes[1] != 0x01 {
        return Err(Error::Msg("не Ed25519 did:key".into()));
    }
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&bytes[2..]);
    VerifyingKey::from_bytes(&raw).map_err(|error| Error::Msg(format!("ключ: {error}")))
}

/// Идентификатор ключа в заголовке подписи: did#<multibase>.
pub fn key_id(did: &str) -> String {
    let suffix = did.rsplit(':').next().unwrap_or(did);
    format!("{did}#{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    #[test]
    fn roundtrip_did_key() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let did = did_from_key(&key.verifying_key());
        assert!(did.starts_with("did:key:z6Mk"));
        assert_eq!(key_from_did(&did).unwrap(), key.verifying_key());
    }
}
