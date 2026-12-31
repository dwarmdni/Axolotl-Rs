//! Rust subset of Axolotl-PM's LevelDB provider. Only open worlds this
//! implementation created. Reject unsupported data before accepting players.
use super::{blocks, generated, write_words, Coords, Edits, Packet, Terrain};
use super::{Containers, Pos};
use crate::bedrock::inventory::{
    containers::{Container, Contents},
    SavedStack,
};
use crate::bedrock::wire::Reader;

use anyhow::{ensure, Context, Result};
use flate2::read::ZlibDecoder;
use rusty_leveldb::{CompressorList, LdbIterator, Options, WriteBatch, DB};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Component, Path},
    rc::Rc,
};

// Private record stored in the same WriteBatch as its chunk.
const CONTAINERS: &[u8] = b"AxolotlContainers1";
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredBox {
    pos: Pos,
    items: Vec<SavedStack>,
}

const VERSION: u8 = 42;
const RAW_DEFLATE: u8 = 4;
mod level;
use super::deflate::RawDeflate;
use level::Level;

type States = HashMap<i32, Vec<u8>>;
fn states() -> Result<States> {
    let mut raw = Vec::new();
    ZlibDecoder::new(&include_bytes!("../../../protocol/2259/states.zlib")[..])
        .read_to_end(&mut raw)?;
    let mut r = Reader(&raw);
    let mut states = HashMap::new();
    while !r.0.is_empty() {
        let id = r.uint()? as i32;
        states.insert(id, r.bytes()?.to_owned());
    }
    Ok(states)
}
pub(super) struct Storage {
    db: DB,
    level: Level,
    states: States,
    bds: bool,
}
fn key((x, z): Coords, suffix: &[u8]) -> Vec<u8> {
    [
        x.to_le_bytes().as_slice(),
        z.to_le_bytes().as_slice(),
        suffix,
    ]
    .concat()
}
fn biome_data() -> Vec<u8> {
    let mut data = vec![0; 512];
    for _ in -4..20 {
        data.extend([0, 1, 0, 0, 0]);
    }
    data
}

impl Storage {
    fn open(
        root: &Path,
        name: &str,
        env: &mut super::Environment,
        base: Option<&super::bds::World>,
    ) -> Result<Self> {
        ensure!(
            matches!(
                Path::new(name).components().collect::<Vec<_>>().as_slice(),
                [Component::Normal(_)]
            ) && !name.contains(['/', '\\']),
            "invalid level-name"
        );
        fs::create_dir_all(root)?;
        let directory = root.join(name);
        let marker_name = base.map_or(level::MARKER, |b| b.marker.as_str());
        let marker = directory.join(marker_name);
        let db = directory.join("db");
        let new = match fs::create_dir(&directory) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e.into()),
        };
        if !new {
            ensure!(
                !directory.is_symlink()
                    && !db.is_symlink()
                    && marker.is_file()
                    && db.join("CURRENT").is_file(),
                "refusing to modify existing or incomplete world {}",
                directory.display()
            );
        }
        let level = Level::prepare(&directory, name, new, env, marker_name)?;
        if let Some(b) = base {
            ensure!(
                env.seed == b.seed
                    && b.chunks
                        .read()
                        .unwrap()
                        .contains_key(&super::coords(env.spawn)),
                "BDS source mismatch"
            );
        }
        let mut compressors = CompressorList::default();
        compressors.set_with_id(RAW_DEFLATE, RawDeflate);
        let options = Options {
            block_size: 65536,
            compressor: RAW_DEFLATE,
            compressor_list: Rc::new(compressors),
            paranoid_checks: true,
            create_if_missing: new,
            // create_dir above reserves a new world exclusively. The library's
            // logger creates db/ before it checks error_if_exists.
            error_if_exists: false,
            ..Default::default()
        };
        let storage = Self {
            db: DB::open(db, options)?,
            level,
            states: states()?,
            bds: base.is_some(),
        };
        if new {
            storage.level.create()?;
        } else {
            storage.level.verify()?;
        }
        Ok(storage)
    }

    fn restore(
        &mut self,
        terrain: &Terrain,
        containers: &mut HashMap<Coords, Containers>,
    ) -> Result<HashMap<Coords, Edits>> {
        let mut pending = Vec::new();
        let mut chunks = HashMap::<Coords, Edits>::new();
        let mut iter = self.db.new_iter()?;
        while let Some((key, data)) = iter.next() {
            ensure!(key.len() >= 9, "short chunk key");
            let coords = (
                i32::from_le_bytes(key[..4].try_into()?),
                i32::from_le_bytes(key[4..8].try_into()?),
            );
            ensure!(
                !self.bds || terrain.fingerprint(coords).is_some(),
                "outside source"
            );
            match &key[8..] {
                b"AxolotlBdsEdits1" if self.bds => {
                    let (fingerprint, sections): (
                        [u8; 32],
                        std::collections::BTreeMap<i32, super::Section>,
                    ) = serde_json::from_slice(&data)?;
                    ensure!(
                        terrain.fingerprint(coords) == Some(fingerprint),
                        "changed BDS base under player edits"
                    );
                    let mut edits = Edits::new();
                    for (sy, section) in sections {
                        ensure!(
                            (-4..20).contains(&sy)
                                && !section.is_empty()
                                && section.windows(2).all(|w| w[0].0 < w[1].0)
                                && section
                                    .iter()
                                    .all(|&(i, id)| i < 4096 && self.states.contains_key(&id)),
                            "bad BDS edit"
                        );
                        edits.insert(sy, std::sync::Arc::new(section));
                    }
                    chunks.insert(coords, edits);
                }
                CONTAINERS => {
                    let records: Vec<StoredBox> = serde_json::from_slice(&data)?;
                    pending.push((coords, records));
                }
                _ if self.bds => anyhow::bail!("unexpected BDS edit record"),
                [0x2c] => ensure!(data == [VERSION], "unsupported chunk version"),
                [0x2b] => ensure!(data == biome_data(), "unsupported biome palette"),
                [0x36] => ensure!(data == [2], "unpopulated chunk"),
                b"PMMPDataVersion" => {
                    ensure!(data == 1i64.to_le_bytes(), "unsupported world data version")
                }
                [0x2f, y] => {
                    let sy = *y as i8 as i32;
                    ensure!((-4..20).contains(&sy), "subchunk outside world");
                    let edits = decode(&data, sy, &self.states)?;
                    if !edits.is_empty() {
                        chunks
                            .entry(coords)
                            .or_default()
                            .insert(sy, std::sync::Arc::new(edits));
                    }
                }
                _ => anyhow::bail!("unsupported world record"),
            }
        }
        for (coord, records) in pending {
            for StoredBox { pos, items } in records {
                ensure!(
                    super::coords(pos) == coord && (-64..320).contains(&pos[1]),
                    "invalid stored container position"
                );
                let block = terrain.lookup(chunks.get(&coord), pos);
                let kind = Container::at(block).context("missing container block")?;
                ensure!(
                    kind != Container::Ender,
                    "ender items belong in player profiles"
                );
                let content = Contents::load(items, kind)?;
                ensure!(
                    containers
                        .entry(coord)
                        .or_default()
                        .insert(pos, content)
                        .is_none(),
                    "duplicate container"
                );
            }
        }
        Ok(chunks)
    }
    fn write(
        &mut self,
        coords: Coords,
        edits: &Edits,
        boxes: Containers,
        fingerprint: Option<[u8; 32]>,
    ) -> Result<()> {
        let mut batch = WriteBatch::default();
        if self.bds {
            let k = key(coords, b"AxolotlBdsEdits1");
            if edits.is_empty() {
                batch.delete(&k);
            } else {
                let sections: std::collections::BTreeMap<_, _> =
                    edits.iter().map(|(sy, s)| (sy, s.as_ref())).collect();
                let fingerprint = fingerprint.context("missing BDS chunk")?;
                batch.put(&k, &serde_json::to_vec(&(fingerprint, sections))?);
            }
        } else {
            batch.put(&key(coords, &[0x2c]), &[VERSION]);
            batch.put(&key(coords, b"PMMPDataVersion"), &1i64.to_le_bytes());
            batch.put(&key(coords, &[0x2b]), &biome_data());
            batch.put(&key(coords, &[0x36]), &[2]);
            for sy in -4..20 {
                let k = key(coords, &[0x2f, sy as u8]);
                if sy != 0 && !edits.contains_key(&sy) {
                    batch.delete(&k);
                    continue;
                }
                let mut p = Packet::default();
                let palette = write_words(&mut p, &blocks(edits, sy), false);
                for block in palette {
                    p.raw(
                        self.states
                            .get(&block)
                            .context("unknown persistent state")?,
                    );
                }
                batch.put(&k, &p.0);
            }
        }
        let k = key(coords, CONTAINERS);
        if boxes.is_empty() {
            batch.delete(&k);
        } else {
            let mut records = Vec::new();
            for (pos, contents) in boxes {
                records.push(StoredBox {
                    pos,
                    items: contents.save()?,
                });
            }
            records.sort_by_key(|r| r.pos);
            batch.put(&k, &serde_json::to_vec(&records)?);
        }
        self.db.write(batch, false)?;
        Ok(())
    }
}

fn decode(data: &[u8], sy: i32, states: &States) -> Result<super::Section> {
    let mut r = Reader(data);
    ensure!(
        r.take(2)? == [8, 1],
        "unsupported subchunk version or layers"
    );
    let flags = r.byte()?;
    let bits = usize::from(flags >> 1);
    ensure!(
        flags & 1 == 0 && matches!(bits, 0..=6 | 8 | 16),
        "invalid disk palette"
    );
    let per_word = 32usize.checked_div(bits).unwrap_or(4096);
    let (words, size) = if bits == 0 {
        (&[][..], 1)
    } else {
        let words = r.take(4096usize.div_ceil(per_word) * 4)?;
        (words, u32::from_le_bytes(r.take(4)?.try_into()?) as usize)
    };
    ensure!(
        size > 0 && size <= 4096 && size <= 1 << bits,
        "invalid palette size"
    );
    let mut palette = Vec::with_capacity(size);
    // Only exact little-endian compounds generated from our pinned registry
    // are accepted. Never guess at a palette entry from another schema.
    for _ in 0..size {
        let (&id, tag) = states
            .iter()
            .find(|(_, tag)| r.0.starts_with(tag))
            .context("unsupported block state")?;
        r.take(tag.len())?;
        palette.push(id);
    }
    r.end()?;
    let mut edits = Vec::new();
    for i in 0usize..4096 {
        let index = if bits == 0 {
            0
        } else {
            let start = i / per_word * 4;
            let word = u32::from_le_bytes(words[start..start + 4].try_into()?);
            (word as usize >> ((i % per_word) * bits)) & ((1 << bits) - 1)
        };
        let id = *palette.get(index).context("bad block index")?;
        if id != generated(sy * 16 + (i & 15) as i32) {
            edits.push((i as u16, id));
        }
    }
    edits.shrink_to_fit();
    Ok(edits)
}
impl Terrain {
    fn fingerprint(&self, coord: Coords) -> Option<[u8; 32]> {
        Some(
            self.base
                .as_ref()?
                .chunks
                .read()
                .unwrap()
                .get(&coord)?
                .fingerprint,
        )
    }
    pub fn attach(&mut self, root: &Path, name: &str) -> Result<()> {
        let mut storage = Storage::open(
            root,
            name,
            self.environment.get_mut().unwrap(),
            self.base.as_ref(),
        )?;
        let mut containers = HashMap::new();
        *self.chunks.get_mut().unwrap() = storage.restore(self, &mut containers)?;
        *self.containers.get_mut().unwrap() = containers;
        *self.storage.get_mut().unwrap() = Some(storage);
        Ok(())
    }
    pub fn save(&self) -> Result<usize> {
        let mut storage = self.storage.lock().unwrap();
        let Some(storage) = storage.as_mut() else {
            return Ok(0);
        };
        let dirty = std::mem::take(&mut *self.dirty.lock().unwrap());
        let result = (|| -> Result<()> {
            for coords in &dirty {
                let (snapshot, boxes) = {
                    let chunks = self.chunks.lock().unwrap();
                    let boxes = self.containers.lock().unwrap();
                    (
                        chunks.get(coords).cloned().unwrap_or_default(),
                        boxes.get(coords).cloned().unwrap_or_default(),
                    )
                };
                storage.write(*coords, &snapshot, boxes, self.fingerprint(*coords))?;
            }
            if !dirty.is_empty() {
                storage.db.flush()?
            }
            let env = *self.environment.lock().unwrap();
            storage.level.save(env)
        })();
        if let Err(e) = result {
            self.dirty.lock().unwrap().extend(dirty);
            return Err(e);
        }
        Ok(dirty.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bedrock::world::{AIR, DIRT, GRASS_BLOCK};
    use std::path::PathBuf;

    struct Root(PathBuf);
    impl Root {
        fn new() -> Result<Self> {
            let id = getrandom::u64().map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let path = std::env::temp_dir().join(format!("axolotl-world-{id}"));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn save_reload_and_restore_flat_chunks() -> Result<()> {
        let root = Root::new()?;
        let path = &root.0;
        let initial;
        let modified;
        {
            let mut terrain = Terrain::default();
            terrain.attach(path, "world")?;
            initial = terrain.chunk(-1, 1).0;
            assert!(terrain.change([-1, 3, 17], GRASS_BLOCK, AIR));
            assert!(terrain.change([-3, -20, 17], AIR, DIRT));
            assert!(terrain.change([3, 319, -1], AIR, GRASS_BLOCK));
            modified = terrain.chunk(-1, 1).0;
            assert_eq!(terrain.save()?, 2);
            assert_eq!(terrain.save()?, 0);
            let mut lock = terrain.storage.lock().unwrap();
            let db = &mut lock.as_mut().unwrap().db;
            assert_eq!(&db.get(&key((-1, 1), &[0x2c])).unwrap()[..], &[42]);
            assert_eq!(&db.get(&key((-1, 1), &[0x2f, 0])).unwrap()[..3], &[8, 1, 4]);
            db.compact_range(&[0], &[255; 32])?;
        }
        {
            let mut terrain = Terrain::default();
            terrain.attach(path, "world")?;
            assert_eq!(terrain.chunk(-1, 1).0, modified);
            assert_eq!(terrain.get([3, 319, -1]), GRASS_BLOCK);
            assert!(terrain.change([-1, 3, 17], AIR, GRASS_BLOCK));
            assert!(terrain.change([-3, -20, 17], DIRT, AIR));
            assert_eq!(terrain.save()?, 1);
        }
        let mut terrain = Terrain::default();
        terrain.attach(path, "world")?;
        assert_eq!(terrain.chunk(-1, 1).0, initial);
        assert_eq!(terrain.get([3, 319, -1]), GRASS_BLOCK);
        Ok(())
    }
    #[test]
    fn existing_world_is_not_modified() -> Result<()> {
        let root = Root::new()?;
        let dir = root.0.join("world");
        fs::create_dir(&dir)?;
        fs::write(dir.join("level.dat"), b"existing level")?;
        assert!(Terrain::default().attach(&root.0, "world").is_err());
        assert!(!dir.join("db").exists());
        assert_eq!(fs::read(dir.join("level.dat"))?, b"existing level");
        for invalid in ["", "..", "../another", "a/b", "a\\b"] {
            assert!(Terrain::default().attach(&root.0, invalid).is_err());
        }
        Ok(())
    }
    #[test]
    fn invalid_block_palette_is_rejected() -> Result<()> {
        let states = states()?;
        for raw in [
            &[8, 1, 0][..],
            &[8, 1, 1, 10, 0, 0, 0],
            &[8, 2, 0],
            &[8, 1, 32, 0],
        ] {
            assert!(decode(raw, 0, &states).is_err());
        }
        Ok(())
    }
    #[test]
    #[ignore = "set AXOLOTL_BDS_SOURCE to an existing BDS snapshot directory"]
    fn bds_export_roundtrip() -> Result<()> {
        let source =
            PathBuf::from(std::env::var_os("AXOLOTL_BDS_SOURCE").context("missing BDS source")?);
        let root = Root::new()?;
        let open = || -> Result<Terrain> {
            let mut t = Terrain::default();
            t.load_bds(&source, None)?;
            t.attach(&root.0, "vanilla")?;
            Ok(t)
        };
        let t = open()?;
        let env = *t.environment.lock().unwrap();
        let [x, y, z] = env.spawn;
        assert_eq!(t.safe_spawn(env.spawn).block(), env.spawn);
        assert_eq!(t.get([x, y, z]), AIR);
        let pos = [x, y - 1, z];
        let block = t.get(pos);
        assert_ne!(block, AIR);
        let coords: Vec<_> = t
            .base
            .as_ref()
            .unwrap()
            .chunks
            .read()
            .unwrap()
            .keys()
            .copied()
            .collect();
        for (cx, cz) in coords {
            assert_eq!(
                t.get([cx * 16, -64, cz * 16]),
                crate::bedrock::world::BEDROCK
            );
            assert_eq!(t.get([cx * 16, 319, cz * 16]), AIR);
            let p = t.chunk(cx, cz);
            let mut r = Reader(&p.0);
            assert_eq!(
                (r.uint()?, r.int()?, r.int()?, r.int()?, r.uint()?),
                (0x3a, cx, cz, 0, 24)
            );
            assert_eq!(r.take(3)?, [0; 3]);
            assert!(r.bytes()?.len() > 48);
            assert_eq!(r.byte()?, 0);
            r.end()?;
        }
        let packet = || t.chunk(x >> 4, z >> 4).0;
        let initial = packet();
        assert!(t.change(pos, block, AIR));
        let modified = packet();
        assert_ne!(modified, initial);
        assert_eq!(t.save()?, 1);
        drop(t);
        assert!(Terrain::default().attach(&root.0, "vanilla").is_err());
        let t = open()?;
        assert_eq!(t.get(pos), AIR);
        assert_eq!(t.chunk(x >> 4, z >> 4).0, modified);
        assert!(t.change(pos, AIR, block));
        assert_eq!(t.save()?, 1);
        drop(t);
        assert_eq!(open()?.chunk(x >> 4, z >> 4).0, initial);
        Ok(())
    }
}
