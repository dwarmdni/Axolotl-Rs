//! Sparse player edits over the flat preset or an immutable BDS snapshot.
pub(crate) mod bds;
mod deflate;
mod storage;
use super::inventory::containers::{Contents, EMPTY};
type Containers = HashMap<Pos, Arc<Contents>>;
use super::environment::Environment;
use super::{
    wire::Packet,
    world::{self, AIR, BEDROCK, DIRT, GRASS_BLOCK},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex},
};
use storage::Storage;
use tokio::sync::broadcast;

pub type Pos = [i32; 3];
type Coords = (i32, i32);
// At most 4096 changes per section. Keep entries sorted by local index.
// Streaming a chunk or saving it shares snapshots until the next mutation.
type Section = Vec<(u16, i32)>;
type Edits = BTreeMap<i32, Arc<Section>>;

#[derive(serde::Serialize)]
pub(super) struct Counts {
    pub chunks: usize,
    pub sections: usize,
    pub changes: usize,
    pub reserved_bytes: usize,
    pub dirty_chunks: usize,
}

// Keep both states from the successful edit. A later edit may have already
// replaced the block by the time another viewer processes this notification.
#[derive(Clone, Copy)]
pub(super) struct BlockChange {
    pub pos: Pos,
    before: i32,
    after: i32,
}
impl BlockChange {
    pub fn append(self, out: &mut Vec<Packet>) {
        out.push(block_update(self.pos, self.after));
        if self.after == AIR {
            // LevelEvent::PARTICLE_DESTROY plays both the material sound
            // and the debris effect. A separate break sound would double it.
            out.push(super::world_event::level_event(
                2001,
                self.pos.map(|n| n as f32 + 0.5),
                self.before,
            ));
        }
    }
}

pub struct Terrain {
    base: Option<bds::World>,
    pub(super) environment: Mutex<Environment>,
    chunks: Mutex<HashMap<Coords, Edits>>,
    updates: broadcast::Sender<BlockChange>,
    dirty: Mutex<HashSet<Coords>>,
    storage: Mutex<Option<Storage>>,
    containers: Mutex<HashMap<Coords, Containers>>,
}
impl Default for Terrain {
    fn default() -> Self {
        Self {
            base: None,
            environment: Mutex::new(Environment::new(0, 2)),
            chunks: Mutex::default(),
            dirty: Mutex::default(),
            storage: Mutex::default(),
            containers: Mutex::default(),
            updates: broadcast::channel(2048).0,
        }
    }
}
pub fn generated(y: i32) -> i32 {
    match y {
        0 => BEDROCK,
        1 | 2 => DIRT,
        3 => GRASS_BLOCK,
        _ => AIR,
    }
}
fn coords([x, _, z]: Pos) -> Coords {
    (x >> 4, z >> 4)
}
fn index([x, y, z]: Pos) -> u16 {
    (((x & 15) << 8) | ((z & 15) << 4) | (y & 15)) as u16
}
fn edited(chunk: Option<&Edits>, pos: Pos) -> Option<i32> {
    chunk.and_then(|c| c.get(&(pos[1] >> 4))).and_then(|s| {
        s.binary_search_by_key(&index(pos), |e| e.0)
            .ok()
            .map(|i| s[i].1)
    })
}
impl Terrain {
    pub(super) fn load_bds(
        &mut self,
        path: &std::path::Path,
        seed: Option<i64>,
    ) -> anyhow::Result<()> {
        let base = bds::World::load(path)?;
        anyhow::ensure!(
            seed.is_none_or(|s| s == base.seed),
            "level-seed differs from BDS source"
        );
        let env = self.environment.get_mut().unwrap();
        env.seed = base.seed;
        env.spawn = base.spawn;
        self.base = Some(base);
        Ok(())
    }
    pub(super) fn start_bds(&mut self, generator: bds::Generator) {
        self.base
            .as_mut()
            .expect("BDS snapshot prepared")
            .start(generator);
    }
    pub(super) fn contains(&self, pos: Pos) -> bool {
        self.base
            .as_ref()
            .is_none_or(|base| base.chunks.read().unwrap().contains_key(&coords(pos)))
    }
    pub(super) fn request_chunk(&self, coord: Coords) -> bool {
        if let Some(tx) = self.base.as_ref().and_then(|b| b.requests.as_ref()) {
            let _ = tx.tx.try_send(coord);
            return true;
        }
        false
    }
    fn original(&self, pos: Pos) -> i32 {
        match &self.base {
            None => generated(pos[1]),
            Some(base) => base
                .chunks
                .read()
                .unwrap()
                .get(&coords(pos))
                .map_or(AIR, |chunk| chunk.get(pos)),
        }
    }
    fn lookup(&self, chunk: Option<&Edits>, pos: Pos) -> i32 {
        edited(chunk, pos).unwrap_or_else(|| self.original(pos))
    }
    pub(super) fn counts(&self) -> Counts {
        let chunks = self.chunks.lock().unwrap();
        let mut counts = Counts {
            chunks: chunks.len(),
            sections: 0,
            changes: 0,
            reserved_bytes: 0,
            dirty_chunks: self.dirty.lock().unwrap().len(),
        };
        for section in chunks.values().flat_map(|chunk| chunk.values()) {
            counts.sections += 1;
            counts.changes += section.len();
            counts.reserved_bytes += section.capacity() * std::mem::size_of::<(u16, i32)>();
        }
        counts
    }
    pub(super) fn compact(&self) -> (usize, usize) {
        let mut chunks = self.chunks.lock().unwrap();
        let mut count = 0;
        let mut bytes = 0;
        for section in chunks.values_mut().flat_map(|chunk| chunk.values_mut()) {
            // Never copy a snapshot still held by a sender or autosave.
            if let Some(entries) = Arc::get_mut(section) {
                let before = entries.capacity();
                entries.shrink_to_fit();
                if entries.capacity() < before {
                    count += 1;
                    bytes += (before - entries.capacity()) * std::mem::size_of::<(u16, i32)>();
                }
            }
        }
        chunks.shrink_to_fit();
        self.dirty.lock().unwrap().shrink_to_fit();
        (count, bytes)
    }
    // Search the destination column for two free blocks, as in World::getSafeSpawn.
    // Gameplay currently treats non-air blocks as full cubes.
    pub fn safe_spawn(&self, [x, y, z]: Pos) -> super::Pose {
        let mut y = y.clamp(-64, 318);
        let chunks = self.chunks.lock().unwrap();
        let chunk = chunks.get(&coords([x, y, z]));
        let air = |y| self.lookup(chunk, [x, y, z]) == AIR;
        while y > -64 && air(y) {
            y -= 1;
        }
        while y < 320 && (!air(y) || !air(y + 1)) {
            y += 1;
        }
        super::Pose {
            position: [x as f32 + 0.5, y as f32 + world::EYE_HEIGHT, z as f32 + 0.5],
            rotation: [0.0; 3],
        }
    }
    pub(super) fn subscribe(&self) -> broadcast::Receiver<BlockChange> {
        self.updates.subscribe()
    }
    pub fn get(&self, pos: Pos) -> i32 {
        self.lookup(self.chunks.lock().unwrap().get(&coords(pos)), pos)
    }
    pub(super) fn container(&self, pos: Pos) -> Arc<Contents> {
        self.containers
            .lock()
            .unwrap()
            .get(&coords(pos))
            .and_then(|chunk| chunk.get(&pos))
            .cloned()
            .unwrap_or_else(|| EMPTY.clone())
    }
    pub(super) fn set_container(&self, pos: Pos, contents: Arc<Contents>) -> Arc<Contents> {
        let coord = coords(pos);
        let mut containers = self.containers.lock().unwrap();
        let chunk = containers.entry(coord).or_default();
        let value = if contents.empty() {
            chunk.remove(&pos);
            if chunk.is_empty() {
                containers.remove(&coord);
            }
            EMPTY.clone()
        } else {
            chunk.insert(pos, contents.clone());
            contents
        };
        self.dirty.lock().unwrap().insert(coord);
        value
    }

    pub fn change(&self, pos: Pos, expected: i32, new: i32) -> bool {
        if !self.contains(pos) || !(-64..320).contains(&pos[1]) || new == expected {
            return false;
        }
        let mut chunks = self.chunks.lock().unwrap();
        let coord = coords(pos);
        // Until portable shulker NBT and spilling inventories are supported,
        // never destroy or replace a block that still owns items.
        if self.lookup(chunks.get(&coord), pos) != expected || !self.container(pos).empty() {
            return false;
        }
        let sy = pos[1] >> 4;
        let chunk = chunks.entry(coord).or_default();
        let sub = Arc::make_mut(chunk.entry(sy).or_default());
        let key = index(pos);
        let found = sub.binary_search_by_key(&key, |e| e.0);
        if new == self.original(pos) {
            // The precondition checked above means the old value was an edit.
            sub.remove(found.expect("existing edit"));
            if sub.is_empty() {
                chunk.remove(&sy);
            }
            if chunk.is_empty() {
                chunks.remove(&coord);
            }
        } else {
            match found {
                Ok(i) => sub[i].1 = new,
                Err(i) => sub.insert(i, (key, new)),
            }
        }
        self.dirty.lock().unwrap().insert(coord);
        let _ = self.updates.send(BlockChange {
            pos,
            before: expected,
            after: new,
        });
        true
    }
    pub fn update(&self, pos: Pos) -> Packet {
        block_update(pos, self.get(pos))
    }
    pub fn chunk(&self, x: i32, z: i32) -> Packet {
        let edits = self.chunks.lock().unwrap().get(&(x, z)).cloned();
        let mut p = Packet::new(0x3a);
        p.int(x);
        p.int(z);
        p.int(0);
        let mut data = Packet::default();
        let (count, bytes) = if let Some(base) = &self.base {
            base.chunks.read().unwrap()[&(x, z)].encode(&mut data, &edits.unwrap_or_default());
            (24, data.0.as_slice())
        } else if let Some(edits) = edits {
            let top = edits.keys().next_back().copied().unwrap_or_default().max(0);
            for sy in -4..=top {
                if sy != 0 && !edits.contains_key(&sy) {
                    data.raw(&[8, 0]);
                    continue;
                }
                let blocks = blocks(&edits, sy);
                encode_subchunk(&mut data, &blocks);
            }
            world::biomes(&mut data);
            ((top + 5) as u32, data.0.as_slice())
        } else {
            (5, world::flat_payload())
        };
        p.uint(count);
        p.raw(&[0; 3]);
        p.bytes(bytes);
        p.raw(&[0]);
        p
    }
}

fn block_update(pos: Pos, block: i32) -> Packet {
    let mut p = Packet::new(0x15);
    for coord in pos {
        p.int(coord)
    }
    p.uint(block as u32);
    p.uint(3);
    p.uint(0);
    p
}

fn blocks(edits: &Edits, sy: i32) -> [i32; 4096] {
    let mut blocks = [AIR; 4096];
    if sy == 0 {
        for column in blocks.as_chunks_mut::<16>().0 {
            column[..4].copy_from_slice(&[BEDROCK, DIRT, DIRT, GRASS_BLOCK]);
        }
    }
    if let Some(changes) = edits.get(&sy) {
        for &(i, block) in changes.iter() {
            blocks[usize::from(i)] = block;
        }
    }
    blocks
}

// Network subchunk v8 uses complete palette indices per word. E.g. three
// bits per block leaves two unused bits at the high end of every 32-bit word.
fn encode_subchunk(p: &mut Packet, blocks: &[i32; 4096]) {
    let palette = write_words(p, blocks, true);
    for block in palette {
        p.int(block)
    }
}
fn write_words(p: &mut Packet, blocks: &[i32; 4096], network: bool) -> Vec<i32> {
    let mut palette = Vec::new();
    let mut map = HashMap::new();
    let mut values = [0u16; 4096];
    for (n, &id) in blocks.iter().enumerate() {
        values[n] = *map.entry(id).or_insert_with(|| {
            let value = palette.len() as u16;
            palette.push(id);
            value
        });
    }
    let bits = [0usize, 1, 2, 3, 4, 5, 6, 8, 16]
        .into_iter()
        .find(|bits| palette.len() <= (1 << bits))
        .unwrap();
    p.raw(&[8, 1, ((bits << 1) as u8) | network as u8]);
    if let Some(per_word) = 32usize.checked_div(bits) {
        for group in values.chunks(per_word) {
            let mut word = 0u32;
            for (i, &value) in group.iter().enumerate() {
                word |= u32::from(value) << (i * bits);
            }
            p.raw(&word.to_le_bytes());
        }
        if network {
            p.int(palette.len() as i32)
        } else {
            p.raw(&(palette.len() as u32).to_le_bytes())
        }
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bedrock::wire::Reader;
    #[test]
    fn palette_indices_round_trip() -> anyhow::Result<()> {
        for (n, bits) in [
            (1, 0),
            (2, 1),
            (3, 2),
            (5, 3),
            (10, 4),
            (25, 5),
            (41, 6),
            (79, 8),
            (300, 16),
        ] {
            let mut blocks = [0; 4096];
            for (i, v) in blocks.iter_mut().enumerate() {
                *v = 5000 + (i % n) as i32;
            }
            let mut p = Packet::default();
            encode_subchunk(&mut p, &blocks);
            let mut r = Reader(&p.0);
            assert_eq!(r.take(3)?, [8, 1, (bits * 2 + 1) as u8]);
            if let Some(per_word) = 32usize.checked_div(bits) {
                for group in blocks.chunks(per_word) {
                    let word = u32::from_le_bytes(r.take(4)?.try_into()?);
                    for (i, &value) in group.iter().enumerate() {
                        let index = (word >> (i * bits)) & ((1 << bits) - 1);
                        assert_eq!(index as i32 + 5000, value);
                    }
                }
                assert_eq!(r.int()?, n as i32);
            }
            for i in 0..n {
                assert_eq!(r.int()?, 5000 + i as i32)
            }
            r.end()?;
        }
        Ok(())
    }
    #[test]
    fn rapid_break_and_replace_keep_the_original_material() -> anyhow::Result<()> {
        let terrain = Terrain::default();
        let mut rx = terrain.subscribe();
        let pos = [-3, 3, 0];
        assert!(terrain.change(pos, GRASS_BLOCK, AIR));
        assert!(!terrain.change(pos, GRASS_BLOCK, AIR));
        assert!(terrain.change(pos, AIR, DIRT));
        let mut packets = vec![];
        while let Ok(change) = rx.try_recv() {
            change.append(&mut packets);
        }
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[0].0, block_update(pos, AIR).0);
        let mut r = crate::bedrock::wire::Reader(&packets[1].0);
        assert_eq!((r.uint()?, r.int()?), (0x19, 2001));
        assert_eq!([r.float()?, r.float()?, r.float()?], [-2.5, 3.5, 0.5]);
        assert_eq!(r.int()?, GRASS_BLOCK);
        r.end()?;
        assert_eq!(packets[2].0, block_update(pos, DIRT).0);
        Ok(())
    }

    #[test]
    fn edited_chunk_and_cleanup() -> anyhow::Result<()> {
        let terrain = Terrain::default();
        let initial = terrain.chunk(-2, -1);
        let mut updates = terrain.subscribe();
        for pos in [[-17, -64, -1], [-17, 3, -1], [-17, 319, -1]] {
            let old = generated(pos[1]);
            assert!(terrain.change(pos, old, 123));
            assert_eq!(updates.try_recv()?.pos, pos);
            assert_eq!(terrain.get(pos), 123);
            assert!(!terrain.change(pos, old, 321));
            assert_ne!(terrain.chunk(-2, -1).0, initial.0);
            assert_eq!(terrain.get([-16, pos[1], -1]), old);
            assert!(terrain.change(pos, 123, old));
            assert_eq!(updates.try_recv()?.pos, pos);
            assert_eq!(terrain.chunk(-2, -1).0, initial.0);
        }
        assert!(terrain.chunks.lock().unwrap().is_empty());
        assert!(!terrain.change([0, 320, 0], AIR, DIRT));
        Ok(())
    }
}

#[cfg(test)]
mod compact_tests {
    use super::*;
    #[test]
    fn compact_preserves_edits_and_live_snapshots() {
        let world = Terrain::default();
        for i in (0..4096).rev() {
            let p = [i >> 8, -64 + (i & 15), (i >> 4) & 15];
            assert!(world.change(p, AIR, DIRT));
        }
        let snapshot = world.chunks.lock().unwrap()[&(0, 0)].clone();
        for i in 1..4096 {
            let p = [i >> 8, -64 + (i & 15), (i >> 4) & 15];
            assert!(world.change(p, DIRT, AIR));
        }
        assert_eq!(blocks(&snapshot, -4), [DIRT; 4096]);
        let packet = world.chunk(0, 0);
        let before = world.counts();
        let (count, bytes) = world.compact();
        assert_eq!(count, 1);
        assert_eq!(world.counts().reserved_bytes + bytes, before.reserved_bytes);
        assert_eq!(world.counts().changes, 1);
        assert_eq!(world.counts().dirty_chunks, 1);
        assert_eq!(packet.0, world.chunk(0, 0).0);
        assert_eq!(world.compact(), (0, 0));
        assert!(world.change([0, -64, 0], DIRT, AIR));
        assert_eq!(world.counts().chunks, 0);
    }
}
