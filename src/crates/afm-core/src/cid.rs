use sha2::{Digest, Sha256};

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

/// CIDv1, codec raw (0x55), multihash sha2-256.
pub fn cid_raw(data: &[u8]) -> String {
    cid_raw_from_sha256(&sha256(data))
}

/// CIDv1 raw из готового SHA-256, без повторного хеширования.
pub fn cid_raw_from_sha256(digest: &[u8; 32]) -> String {
    encode(&[0x01, 0x55, 0x12, 0x20], digest)
}

/// CIDv1, codec json (0x0200), multihash sha2-256.
pub fn cid_json(data: &[u8]) -> String {
    encode(&[0x01, 0x80, 0x04, 0x12, 0x20], &sha256(data))
}

fn encode(prefix: &[u8], digest: &[u8; 32]) -> String {
    let mut bytes = Vec::with_capacity(prefix.len() + digest.len());
    bytes.extend_from_slice(prefix);
    bytes.extend_from_slice(digest);
    let text = data_encoding::BASE32_NOPAD
        .encode(&bytes)
        .to_ascii_lowercase();
    format!("b{text}")
}

/// Байты multihash из CID AFMN: ключ для IPFS DHT (sha2-256, 0x12 0x20).
pub fn multihash(text: &str) -> Option<Vec<u8>> {
    if !is_cid(text) {
        return None;
    }
    let raw = data_encoding::BASE32_NOPAD
        .decode(text[1..].to_ascii_uppercase().as_bytes())
        .ok()?;
    if raw.len() < 36 {
        return None;
    }
    let start = raw.len() - 34;
    if raw[start] != 0x12 || raw[start + 1] != 0x20 {
        return None;
    }
    Some(raw[start..].to_vec())
}

pub fn is_cid(text: &str) -> bool {
    text.len() > 20
        && text.starts_with('b')
        && text[1..]
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || (b'2'..=b'7').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_cid_is_stable() {
        assert_eq!(
            cid_raw(b""),
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
        );
    }

    #[test]
    fn json_cid_starts_with_bagaai() {
        assert!(cid_json(b"{}").starts_with("bagaai"));
    }

    #[test]
    fn cid_from_digest_matches_raw() {
        assert_eq!(cid_raw_from_sha256(&sha256(b"abc")), cid_raw(b"abc"));
    }

    #[test]
    fn multihash_matches_digest() {
        let cid = cid_raw(b"abc");
        let hash = multihash(&cid).expect("multihash");
        assert_eq!(hash.len(), 34);
        assert_eq!(&hash[..2], &[0x12, 0x20]);
        assert_eq!(&hash[2..], &sha256(b"abc"));
        assert!(multihash("bafkrei").is_none());
    }

    #[test]
    fn rejects_bad_cid() {
        assert!(!is_cid("bafkrei"));
        assert!(!is_cid(
            "xafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
        ));
    }
}
