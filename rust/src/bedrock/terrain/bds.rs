//! Immutable vanilla Overworld exported by tools/bds.py. Keep network palettes
//! packed in memory and expand only the primary layer of edited sections.
use super::{coords, index, Coords, Edits, Packet, Pos, AIR};
use crate::bedrock::wire::Reader;
use anyhow::{ensure, Context, Result};
use flate2::read::ZlibDecoder;
use openssl::sha::sha256;
use std::{collections::HashMap, fs, io::Read, path::Path};

#[derive(serde::Deserialize)]
struct Manifest {
    format: String,
    seed: i64,
    spawn: [i32; 2],
    radius: i32,
    center: Option<Coords>,
    files: HashMap<String, String>,
}

fn digest(bytes: &[u8]) -> String {
    sha256(bytes).iter().map(|v| format!("{v:02x}")).collect()
}

use std::sync::{
    mpsc::{sync_channel, SyncSender},
    Arc, RwLock,
};
const FORMAT: &str = "bds-1.26.70.3-v1";
impl Manifest {
    fn read_chunks(&self, path: &Path, (cx, cz): Coords) -> Result<Chunks> {
        let mut chunks = HashMap::new();
        for i in cx - self.radius..=cx + self.radius {
            for j in cz - self.radius..=cz + self.radius {
                let file = format!("{i}.{j}.z");
                let data = fs::read(path.join(&file))?;
                ensure!(
                    self.files.get(&file) == Some(&digest(&data)),
                    "changed BDS chunk {file}"
                );
                let mut raw = Vec::new();
                ZlibDecoder::new(&data[..])
                    .take(2_097_153)
                    .read_to_end(&mut raw)?;
                ensure!(raw.len() <= 2_097_152, "oversized BDS chunk");
                chunks.insert((i, j), Chunk::parse((i, j), &raw).with_context(|| file)?);
            }
        }
        Ok(chunks)
    }
}

type Chunks = HashMap<Coords, Chunk>;

fn region_center((x, z): Coords, (cx, cz): Coords) -> Coords {
    (
        cx + (x - cx + 4).div_euclid(9) * 9,
        cz + (z - cz + 4).div_euclid(9) * 9,
    )
}

fn region_name((x, z): Coords) -> String {
    format!("{x}.{z}")
}

fn load_region(path: &Path, seed: i64, origin: Coords) -> Result<Chunks> {
    let m: Manifest = serde_json::from_slice(&fs::read(path.join("manifest.json"))?)?;
    let center = m.center.context("missing BDS region center")?;
    ensure!(
        m.seed == seed
            && m.radius == 4
            && m.format == FORMAT
            && center.0.unsigned_abs() <= 1_875_050
            && center.1.unsigned_abs() <= 1_875_050
            && region_center(center, origin) == center
            && path.file_name() == Some(std::ffi::OsStr::new(&region_name(center))),
        "wrong BDS region"
    );
    m.read_chunks(path, center)
}

fn worker(
    path: &Path,
    seed: i64,
    origin: Coords,
    chunks: Arc<RwLock<Chunks>>,
) -> SyncSender<Coords> {
    let (tx, rx) = sync_channel::<Coords>(128);
    let root = path.to_owned();
    std::thread::spawn(move || {
        // Batch duplicate requests from multiple views off the tick thread.
        let mut pending = std::collections::BTreeSet::new();
        let mut loaded = std::collections::HashSet::new();
        while let Ok(coord) = rx.recv() {
            pending.insert(region_center(coord, origin));
            std::thread::sleep(std::time::Duration::from_millis(500));
            for coord in rx.try_iter().take(128) {
                pending.insert(region_center(coord, origin));
            }
            for center in std::mem::take(&mut pending) {
                if loaded.contains(&center) {
                    continue;
                }
                let name = region_name(center);
                let region = root.join("regions").join(&name);
                if region.is_dir() {
                    match load_region(&region, seed, origin) {
                        Ok(new) => {
                            loaded.insert(center);
                            let mut map = chunks.write().unwrap();
                            for (coord, chunk) in new {
                                map.entry(coord).or_insert(chunk);
                            }
                        }
                        Err(e) => eprintln!("Failed to load BDS region {name}: {e:#}"),
                    }
                } else if let Err(e) = fs::File::create_new(root.join("requests").join(&name)) {
                    if e.kind() != std::io::ErrorKind::AlreadyExists {
                        eprintln!("Failed to request BDS region {name}: {e}");
                    }
                }
            }
        }
    });
    tx
}

pub(super) struct World {
    pub seed: i64,
    pub spawn: Pos,
    pub marker: String,
    pub chunks: Arc<RwLock<Chunks>>,
    pub requests: Option<SyncSender<Coords>>,
}
impl World {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path.join("manifest.json"))?;
        let m: Manifest = serde_json::from_slice(&bytes)?;
        let [x, z] = m.spawn;
        ensure!(
            m.format == FORMAT
                && m.center.is_none()
                && (2..=32).contains(&m.radius)
                && super::world::valid_spawn([x, 0, z]),
            "invalid BDS manifest"
        );
        let origin = (x >> 4, z >> 4);
        let mut chunks = m.read_chunks(path, origin)?;
        let regions = path.join("regions");
        if regions.exists() {
            for entry in fs::read_dir(&regions)? {
                let path = entry?.path();
                if path.is_dir() {
                    for (coord, chunk) in load_region(&path, m.seed, origin)? {
                        chunks.entry(coord).or_insert(chunk);
                    }
                }
            }
        }
        // BDS can leave SpawnY at 32767. Resolve it against generated terrain.
        let chunk = &chunks[&(x >> 4, z >> 4)];
        let y = (-64..=317)
            .rev()
            .find(|&y| chunk.get([x, y, z]) != AIR)
            .context("no floor at BDS spawn")?
            + 1;
        ensure!(
            chunk.get([x, y, z]) == AIR && chunk.get([x, y + 1, z]) == AIR,
            "blocked spawn"
        );
        let chunks = Arc::new(RwLock::new(chunks));
        let requests = path
            .join("requests")
            .is_dir()
            .then(|| worker(path, m.seed, origin, chunks.clone()));
        Ok(Self {
            requests,
            seed: m.seed,
            spawn: [x, y, z],
            marker: format!(".axolotl-rs-bds-v1-{}", digest(&bytes)),
            chunks,
        })
    }
}

struct Layer {
    raw: Vec<u8>,
    palette: Vec<i32>,
}
impl Layer {
    fn read(r: &mut Reader<'_>, biome: bool) -> Result<Self> {
        let start = r.0;
        let h = r.byte()?;
        let bits = usize::from(h >> 1);
        ensure!(
            h & 1 == 1 && matches!(bits, 0..=6 | 8 | 16),
            "invalid BDS palette"
        );
        let count = if bits == 0 {
            1
        } else {
            r.take(4096usize.div_ceil(32 / bits) * 4)?;
            r.int()? as usize
        };
        ensure!(
            (1..=(1 << bits).min(4096)).contains(&count),
            "invalid palette length"
        );
        let mut palette = Vec::with_capacity(count);
        for _ in 0..count {
            let id = r.int()?;
            ensure!(
                biome || (0..25047).contains(&id),
                "unknown protocol 2259 block state"
            );
            palette.push(id);
        }
        let layer = Self {
            raw: start[..start.len() - r.0.len()].to_vec(),
            palette,
        };
        if count < 1 << bits {
            ensure!(
                (0..4096).all(|i| layer.palette_index(i) < count),
                "invalid BDS palette index"
            );
        }
        Ok(layer)
    }
    fn palette_index(&self, i: usize) -> usize {
        let bits = usize::from(self.raw[0] >> 1);
        if bits == 0 {
            return 0;
        }
        let per = 32 / bits;
        let offset = 1 + 4 * (i / per);
        let word = u32::from_le_bytes(self.raw[offset..offset + 4].try_into().unwrap());
        ((word as usize) >> ((i % per) * bits)) & ((1 << bits) - 1)
    }
    fn get(&self, i: usize) -> i32 {
        self.palette[self.palette_index(i)]
    }
}

pub(super) struct Chunk {
    pub fingerprint: [u8; 32],
    sections: Vec<Vec<Layer>>,
    biomes: Vec<u8>,
    tiles: Vec<(Pos, Vec<u8>)>,
}
impl Chunk {
    fn parse(coord: Coords, raw: &[u8]) -> Result<Self> {
        let mut r = Reader(raw);
        let mut sections = Vec::new();
        for _ in -4..20 {
            let header = r.take(2)?;
            ensure!(header[0] == 8 && header[1] <= 2, "bad BDS subchunk");
            let mut layers = Vec::new();
            for _ in 0..header[1] {
                layers.push(Layer::read(&mut r, false)?);
            }
            sections.push(layers);
        }
        let mut biomes = Vec::new();
        for sy in -4..20 {
            if sy > -4 && r.0.first() == Some(&255) {
                r.byte()?;
                biomes.push(255);
            } else {
                biomes.extend(Layer::read(&mut r, true)?.raw);
            }
        }
        let mut tiles = Vec::new();
        while !r.0.is_empty() {
            let mut pos = [0; 3];
            for n in &mut pos {
                *n = i32::from_le_bytes(r.take(4)?.try_into()?);
            }
            ensure!(
                coords(pos) == coord && (-64..320).contains(&pos[1]),
                "invalid block entity"
            );
            let n = u32::from_le_bytes(r.take(4)?.try_into()?);
            tiles.push((pos, r.take(n as usize)?.to_owned()));
        }
        Ok(Self {
            fingerprint: sha256(raw),
            sections,
            biomes,
            tiles,
        })
    }
    pub fn get(&self, pos: Pos) -> i32 {
        self.sections
            .get(((pos[1] >> 4) + 4) as usize)
            .and_then(|s| s.first())
            .map_or(AIR, |layer| layer.get(index(pos) as usize))
    }
    pub fn encode(&self, out: &mut Packet, edits: &Edits) {
        for (sy, layers) in (-4..20).zip(&self.sections) {
            if let Some(changes) = edits.get(&sy) {
                let mut blocks = std::array::from_fn(|i| layers.first().map_or(AIR, |l| l.get(i)));
                for &(i, id) in changes.iter() {
                    blocks[i as usize] = id;
                }
                let start = out.0.len();
                super::encode_subchunk(out, &blocks);
                if let Some(water) = layers.get(1) {
                    out.0[start + 1] = 2;
                    out.raw(&water.raw);
                }
            } else {
                out.raw(&[8, layers.len() as u8]);
                for layer in layers {
                    out.raw(&layer.raw);
                }
            }
        }
        out.raw(&self.biomes);
        out.raw(&[0]);
        for (pos, nbt) in &self.tiles {
            if super::edited(Some(edits), *pos).is_none() {
                out.raw(nbt);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bedrock::world::{BEDROCK, DIRT};
    #[test]
    fn region_boundaries() {
        assert_eq!(region_center((-5, 4), (0, 0)), (-9, 0));
        assert_eq!(region_center((4, -4), (0, 0)), (0, 0));
        assert_eq!(region_center((11, 3), (6, -2)), (15, 7));
    }

    #[test]
    #[ignore = "requires AXOLOTL_BDS_SOURCE and a running bds.py --watch"]
    fn bds_new_region() -> Result<()> {
        let path = std::env::var_os("AXOLOTL_BDS_SOURCE").context("missing BDS source")?;
        let world = World::load(Path::new(&path))?;
        let (x, mut z) = coords(world.spawn);
        while world.chunks.read().unwrap().contains_key(&(x, z)) {
            z -= 1;
        }
        let tx = world.requests.as_ref().context("start --watch first")?;
        for _ in 0..180 {
            if let Some(c) = world.chunks.read().unwrap().get(&(x, z)) {
                assert_eq!(c.get([x * 16, -64, z * 16]), BEDROCK);
                return Ok(());
            }
            tx.send((x, z))?;
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        anyhow::bail!("generation timed out")
    }

    #[test]
    fn layers_biomes_and_tiles_survive_edits() -> Result<()> {
        let mut raw = Packet::default();
        raw.raw(&[8, 2, 1]);
        raw.int(BEDROCK);
        raw.raw(&[1]);
        raw.int(14898);
        for _ in 1..24 {
            raw.raw(&[8, 0]);
        }
        raw.raw(&[1, 2]);
        raw.raw(&[255; 23]);
        let mut expected = raw.0.clone();
        let pos = [-1i32, -64, 15];
        for n in pos {
            raw.raw(&n.to_le_bytes());
        }
        raw.raw(&[3, 0, 0, 0, 10, 0, 0]);
        let chunk = Chunk::parse((-1, 0), &raw.0)?;
        assert!(Chunk::parse((0, 0), &raw.0).is_err());
        assert_eq!(chunk.get(pos), BEDROCK);
        let mut out = Packet::default();
        chunk.encode(&mut out, &Edits::new());
        expected.extend([0, 10, 0, 0]);
        assert_eq!(out.0, expected);
        let mut out = Packet::default();
        let edits = Edits::from([(-4, vec![(index(pos), DIRT)].into())]);
        chunk.encode(&mut out, &edits);
        assert_eq!(out.0.pop(), Some(0));
        let changed = Chunk::parse((-1, 0), &out.0)?;
        assert_eq!(changed.get(pos), DIRT);
        assert_eq!(changed.sections[0][1].get(0), 14898);
        assert_eq!(changed.biomes, chunk.biomes);
        assert!(changed.tiles.is_empty());
        assert!(Chunk::parse((-1, 0), &raw.0[..13]).is_err());
        Ok(())
    }
}
