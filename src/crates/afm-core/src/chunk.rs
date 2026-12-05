use sha2::{Digest, Sha256};

pub const CHUNK_SIZE: usize = 262_144;

/// Хеши листьев: sha256(0x00 || chunk). Пустой артефакт даёт один пустой кусок.
pub fn chunk_hashes(data: &[u8]) -> Vec<[u8; 32]> {
    let mut hashes = Vec::new();
    for chunk in data.chunks(CHUNK_SIZE) {
        let mut hasher = Sha256::new();
        hasher.update([0u8]);
        hasher.update(chunk);
        hashes.push(hasher.finalize().into());
    }
    if hashes.is_empty() {
        let mut hasher = Sha256::new();
        hasher.update([0u8]);
        hashes.push(hasher.finalize().into());
    }
    hashes
}

/// Корень дерева: узлы sha256(0x01 || left || right), нечётный узел переносится вверх.
pub fn merkle_root(hashes: &[[u8; 32]]) -> [u8; 32] {
    let mut level = hashes.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut index = 0;
        while index + 1 < level.len() {
            let mut hasher = Sha256::new();
            hasher.update([1u8]);
            hasher.update(level[index]);
            hasher.update(level[index + 1]);
            next.push(hasher.finalize().into());
            index += 2;
        }
        if index < level.len() {
            next.push(level[index]);
        }
        level = next;
    }
    level[0]
}

pub fn root_hex(data: &[u8]) -> String {
    hex::encode(merkle_root(&chunk_hashes(data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_artifact_has_one_chunk() {
        let hashes = chunk_hashes(b"");
        assert_eq!(hashes.len(), 1);
        assert_eq!(merkle_root(&hashes), hashes[0]);
    }

    #[test]
    fn odd_node_is_promoted() {
        let hashes: Vec<[u8; 32]> = (0u8..3).map(|value| [value; 32]).collect();
        let left = merkle_root(&hashes[0..2]);
        let expected = {
            let mut hasher = Sha256::new();
            hasher.update([1u8]);
            hasher.update(left);
            hasher.update(hashes[2]);
            hasher.finalize().to_vec()
        };
        assert_eq!(merkle_root(&hashes).to_vec(), expected);
    }
}
