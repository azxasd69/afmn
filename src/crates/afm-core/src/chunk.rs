use sha2::{Digest, Sha256};

pub const CHUNK_SIZE: usize = 262_144;

/// Хеш листа: sha256(0x00 || chunk).
pub fn leaf_hash(chunk: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([0u8]);
    hasher.update(chunk);
    hasher.finalize().into()
}

/// Хеш узла: sha256(0x01 || left || right).
fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([1u8]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

/// Хеши листьев: sha256(0x00 || chunk). Пустой артефакт даёт один пустой кусок.
pub fn chunk_hashes(data: &[u8]) -> Vec<[u8; 32]> {
    let mut hashes: Vec<[u8; 32]> = data.chunks(CHUNK_SIZE).map(leaf_hash).collect();
    if hashes.is_empty() {
        hashes.push(leaf_hash(b""));
    }
    hashes
}

/// Корень дерева: нечётный узел переносится вверх без хеширования.
pub fn merkle_root(hashes: &[[u8; 32]]) -> [u8; 32] {
    let mut level = hashes.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut index = 0;
        while index + 1 < level.len() {
            next.push(node_hash(&level[index], &level[index + 1]));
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

/// Инкрементальное дерево: корень при памяти O(log n), без хранения всех листьев.
#[derive(Debug, Default, Clone)]
pub struct MerkleFrontier {
    stack: Vec<(u32, [u8; 32])>,
    leaves: usize,
}

impl MerkleFrontier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn leaves(&self) -> usize {
        self.leaves
    }

    pub fn is_empty(&self) -> bool {
        self.leaves == 0
    }

    /// Добавляет лист и сворачивает соседние поддеревья одного уровня.
    pub fn push(&mut self, leaf: [u8; 32]) {
        self.leaves += 1;
        let mut level = 0u32;
        let mut node = leaf;
        while let Some((top_level, top)) = self.stack.last().copied() {
            if top_level != level {
                break;
            }
            self.stack.pop();
            node = node_hash(&top, &node);
            level += 1;
        }
        self.stack.push((level, node));
    }

    /// Корень текущего набора листьев; `None`, если листьев нет.
    pub fn root(&self) -> Option<[u8; 32]> {
        let mut iter = self.stack.iter().rev();
        let (_, mut root) = *iter.next()?;
        for (_, left) in iter {
            root = node_hash(left, &root);
        }
        Some(root)
    }
}

/// Потоковый расчёт SHA-256 и `chunk_root` за один проход по данным.
pub struct StreamChunker {
    hasher: Sha256,
    frontier: MerkleFrontier,
    pending: Vec<u8>,
    size: u64,
}

impl StreamChunker {
    pub fn new() -> Self {
        Self {
            hasher: Sha256::new(),
            frontier: MerkleFrontier::new(),
            pending: Vec::with_capacity(CHUNK_SIZE),
            size: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.hasher.update(data);
        self.size += data.len() as u64;
        while !data.is_empty() {
            let need = CHUNK_SIZE - self.pending.len();
            let take = need.min(data.len());
            self.pending.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.pending.len() == CHUNK_SIZE {
                let leaf = leaf_hash(&self.pending);
                self.frontier.push(leaf);
                self.pending.clear();
            }
        }
    }

    /// Возвращает SHA-256 всех байтов, корень дерева и размер.
    pub fn finish(mut self) -> ([u8; 32], [u8; 32], u64) {
        if !self.pending.is_empty() {
            let leaf = leaf_hash(&self.pending);
            self.frontier.push(leaf);
        }
        if self.frontier.is_empty() {
            self.frontier.push(leaf_hash(b""));
        }
        let digest = self.hasher.finalize().into();
        let root = self.frontier.root().expect("фронт не может быть пустым");
        (digest, root, self.size)
    }
}

impl Default for StreamChunker {
    fn default() -> Self {
        Self::new()
    }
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

    #[test]
    fn frontier_matches_full_tree() {
        for count in [1usize, 2, 3, 4, 5, 7, 1000] {
            let hashes: Vec<[u8; 32]> = (0..count)
                .map(|index| leaf_hash(format!("leaf-{index}").as_bytes()))
                .collect();
            let mut frontier = MerkleFrontier::new();
            for hash in &hashes {
                frontier.push(*hash);
            }
            assert_eq!(frontier.leaves(), count);
            assert_eq!(frontier.root(), Some(merkle_root(&hashes)));
        }
        assert!(MerkleFrontier::new().root().is_none());
    }

    #[test]
    fn stream_chunker_is_split_independent() {
        let data: Vec<u8> = (0..1_000_000).map(|index| (index % 251) as u8).collect();
        let mut chunker = StreamChunker::new();
        for part in data.chunks(7919) {
            chunker.update(part);
        }
        let (digest, root, size) = chunker.finish();
        let expected: [u8; 32] = Sha256::digest(&data).into();
        assert_eq!(size, data.len() as u64);
        assert_eq!(digest, expected);
        assert_eq!(root, merkle_root(&chunk_hashes(&data)));
    }

    #[test]
    fn empty_stream_matches_empty_artifact() {
        let (digest, root, size) = StreamChunker::new().finish();
        let expected: [u8; 32] = Sha256::digest(b"").into();
        assert_eq!(size, 0);
        assert_eq!(digest, expected);
        assert_eq!(hex::encode(root), root_hex(b""));
    }
}
