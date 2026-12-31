//! PreSpawnPacketHandler, flat generator and overworld chunk publisher.
use super::{
    environment::Environment,
    status,
    terrain::Terrain,
    wire::{Packet, Reader},
};
use crate::{
    config::{GameMode, Settings},
    network::{ENGINE, NETWORK_VERSION},
};
use anyhow::Result;
use std::{
    collections::{HashSet, VecDeque},
    sync::OnceLock,
};

include!("../../protocol/2259/ids.rs");
pub const BEFORE: &[u8] = include_bytes!("../../protocol/2259/before.batch");
pub const AFTER: &[u8] = include_bytes!("../../protocol/2259/after.batch");
const BLOCKS: &[u8] = include_bytes!("../../protocol/2259/blocks.bin");
pub(super) const SPAWN: [i32; 3] = [0, 4, 0];
pub const EYE_HEIGHT: f32 = 1.62;

pub fn spawn_position() -> [f32; 3] {
    [0.5, SPAWN[1] as f32 + EYE_HEIGHT, 0.5]
}
pub fn mode(mode: &GameMode) -> i32 {
    match mode {
        GameMode::Survival => 0,
        GameMode::Creative | GameMode::Spectator => 1,
        GameMode::Adventure => 2,
    }
}
fn position(p: &mut Packet, coords: [i32; 3]) {
    for coord in coords {
        p.int(coord)
    }
}

pub(super) fn valid_spawn([x, y, z]: [i32; 3]) -> bool {
    x.unsigned_abs() <= 30_000_000 && z.unsigned_abs() <= 30_000_000 && (-64..=320).contains(&y)
}

pub(super) fn spawn_update(pos: [i32; 3], personal: bool) -> Packet {
    let mut p = Packet::new(0x2b);
    p.int(if personal { 0 } else { 1 });
    position(&mut p, pos);
    p.int(0);
    position(&mut p, if personal { pos } else { [i32::MIN; 3] });
    p
}

fn level_settings(p: &mut Packet, s: &Settings, env: Environment) {
    let seed = if s.bds_source.is_some() {
        env.seed
    } else {
        -1i64
    };
    p.raw(&seed.to_le_bytes());
    p.raw(&[0; 4]); // default biome, empty biome name, overworld
    p.int(1);
    p.int(mode(&s.mode));
    p.raw(&[s.hardcore as u8]);
    p.int(env.difficulty.into());
    position(p, env.spawn);
    p.raw(&[1, 0, 0, 0, 0]); // achievements disabled, editor settings
    p.int(env.time as i32);
    p.raw(&[0, 1, 0]); // education features required for education items
    p.float(0.0);
    p.float(0.0);
    p.raw(&[0, 1, 1]); // platform lock, multiplayer, LAN
    p.int(4);
    p.int(4); // public visibility
    p.raw(&[1, 1]); // commands, texture pack requirement
    p.uint(2);
    for name in ["naturalregeneration", "locatorbar"] {
        p.string(name);
        p.raw(&[0, 1, 0]);
    }
    p.raw(&[0; 5]); // no experiments
    p.raw(&[0, 0, 1]); // no bonus chest or map, member
    p.raw(&4i32.to_le_bytes());
    p.raw(&[0; 10]); // template, pack and persona flags
    p.string(NETWORK_VERSION);
    p.raw(&[0; 8]); // no world limits
    p.raw(&[1, 0, 0, 0, 0, 0, 0, 0]); // new Nether, empty edu URI, no overrides
}

pub(super) fn start_game(
    s: &Settings,
    actor: u32,
    pose: super::Pose,
    player_mode: GameMode,
    env: Environment,
) -> Packet {
    let mut p = Packet::new(0x0b);
    p.int(actor as i32);
    p.uint(actor);
    p.int(mode(&player_mode));
    for f in pose
        .position
        .into_iter()
        .chain(pose.rotation.into_iter().take(2))
    {
        p.float(f)
    }
    level_settings(&mut p, s, env);
    p.string("");
    p.string(&s.motd);
    p.string("");
    p.raw(&[0, 0, 1]); // trial, rewind history, authoritative breaking
    p.raw(&[0; 8]);
    p.int(0);
    p.raw(BLOCKS);
    p.string("");
    p.raw(&[1]);
    p.string(ENGINE);
    p.raw(&[10, 0, 0]); // empty actor properties
    p.raw(&[0; 24]); // checksum and template UUID
    p.raw(&[0, 0, 1, 0]); // server chunks, numeric IDs, disable local sounds, no join info
    p.raw(&[0; 4]); // telemetry strings
    p
}

// The default Axolotl flat preset starts at Y=0. A two-bit palette packs one
// complete vertical column into each little-endian word in X/Z/Y order.
pub(super) fn flat_payload() -> &'static [u8] {
    static FLAT: OnceLock<Vec<u8>> = OnceLock::new();
    FLAT.get_or_init(|| {
        let mut p = Packet::default();
        for _ in -4..0 {
            p.raw(&[8, 0]);
        }
        p.raw(&[8, 1, 5]);
        let column: u32 = 1 | (2 << 2) | (2 << 4) | (3 << 6);
        for _ in 0..256 {
            p.raw(&column.to_le_bytes())
        }
        p.int(4);
        for block in [AIR, BEDROCK, DIRT, GRASS_BLOCK] {
            p.int(block)
        }
        biomes(&mut p);
        p.0
    })
}
pub(super) fn biomes(p: &mut Packet) {
    for _ in -4..20 {
        p.raw(&[1, 2])
    } // single plains biome
    p.raw(&[0]); // no border blocks
}

#[derive(Default)]
pub struct View {
    radius: i32,
    center: (i32, i32),
    sent: HashSet<(i32, i32)>,
    pending: VecDeque<(i32, i32)>,
    spawned: bool,
}
impl View {
    pub fn request(
        &mut self,
        r: &mut Reader<'_>,
        settings: &Settings,
        position: [i32; 3],
        output: &mut Vec<Packet>,
    ) -> Result<()> {
        let radius = r.int()?.clamp(2, settings.view_distance);
        let _max_radius = r.byte()?;
        if self.radius != radius {
            self.radius = radius;
            let mut updated = Packet::new(0x46);
            updated.int(radius);
            output.push(updated);
            output.push(self.recenter(position));
        }
        Ok(())
    }
    fn recenter(&mut self, pos: [i32; 3]) -> Packet {
        let (cx, cz) = (pos[0] >> 4, pos[2] >> 4);
        self.center = (cx, cz);
        let radius = self.radius;
        // A teleport may move several million chunks in one tick.
        let inside =
            |x: i32, z: i32| i64::from(x).pow(2) + i64::from(z).pow(2) <= i64::from(radius).pow(2);
        self.sent.retain(|&(x, z)| inside(x - cx, z - cz));
        let mut needed = Vec::new();
        for x in -radius..=radius {
            for z in -radius..=radius {
                let coords = (cx + x, cz + z);
                if inside(x, z) && !self.sent.contains(&coords) {
                    needed.push((x * x + z * z, coords))
                }
            }
        }
        needed.sort_unstable();
        self.pending = needed.into_iter().map(|(_, coords)| coords).collect();
        let mut p = Packet::new(0x79);
        position(&mut p, pos);
        p.uint(radius as u32 * 16);
        p.raw(&[0; 4]);
        p
    }
    pub fn contains(&self, pos: [i32; 3]) -> bool {
        self.sent.contains(&(pos[0] >> 4, pos[2] >> 4))
    }
    pub fn movement(&mut self, pos: [i32; 3], out: &mut Vec<Packet>) {
        if (pos[0] >> 4, pos[2] >> 4) != self.center {
            out.push(self.recenter(pos));
        }
    }
    pub fn refresh(&mut self) {
        if self.radius > 0 {
            self.sent.clear();
            let (x, z) = self.center;
            self.recenter([x * 16, SPAWN[1], z * 16]);
        }
    }
    pub fn tick(&mut self, terrain: &Terrain) -> Vec<Packet> {
        let mut packets = Vec::new();
        let mut waiting = 0;
        for _ in 0..self.pending.len().min(4) {
            let Some((x, z)) = self.pending.pop_front() else {
                break;
            };
            if !terrain.contains([x * 16, 0, z * 16]) {
                if terrain.request_chunk((x, z)) {
                    self.pending.push_back((x, z));
                    waiting += 1;
                }
                continue;
            }
            self.sent.insert((x, z));
            packets.push(terrain.chunk(x, z));
        }
        if !self.spawned && self.radius > 0 {
            let threshold = (std::f64::consts::PI * f64::from(self.radius.min(4).pow(2))) as usize;
            if self.sent.len() >= threshold
                || self.pending.is_empty()
                || (waiting > 0 && self.sent.len() >= 13)
            {
                self.spawned = true;
                packets.push(status(3));
            }
        }
        packets
    }
    // Combine up to four ordinary terrain groups before spawn. Keep their
    // order and the same PlayerSpawn boundary. Stop early for large edits.
    pub(super) fn prefetch_spawn(&mut self, terrain: &Terrain, packets: &mut Vec<Packet>) {
        for _ in 0..3 {
            if self.spawned
                || self.pending.is_empty()
                || packets.iter().map(|p| p.0.len()).sum::<usize>() >= 16 * 1024
            {
                break;
            }
            packets.extend(self.tick(terrain));
        }
    }

    pub(super) fn sent_count(&self) -> usize {
        self.sent.len()
    }
    pub(super) fn radius(&self) -> i32 {
        self.radius
    }
    pub fn spawned(&self) -> bool {
        self.spawned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bedrock::wire;
    #[test]
    fn pinned_registry_packets() -> Result<()> {
        for (batch, ids) in [
            (BEFORE, vec![0x139, 0x151]),
            (AFTER, vec![0xa2, 0x77, 0x7a]),
        ] {
            let data = wire::decode(batch)?;
            assert_eq!(
                wire::split(&data)?.iter().map(|p| p.0).collect::<Vec<_>>(),
                ids
            );
        }
        assert_eq!(Reader(BLOCKS).uint()?, 125);
        Ok(())
    }
    #[test]
    fn flat_column_palette_and_biomes() -> Result<()> {
        let mut r = Reader(flat_payload());
        assert_eq!(r.take(8)?, [8, 0].repeat(4));
        assert_eq!(r.take(3)?, [8, 1, 5]);
        for _ in 0..256 {
            assert_eq!(r.take(4)?, [233, 0, 0, 0])
        }
        assert_eq!(r.int()?, 4);
        for id in [AIR, BEDROCK, DIRT, GRASS_BLOCK] {
            assert_eq!(r.int()?, id)
        }
        assert_eq!(r.take(48)?, [1, 2].repeat(24));
        assert_eq!(r.byte()?, 0);
        r.end()
    }
    #[test]
    fn spawn_prefetch_preserves_chunk_order_and_spawn_boundary() {
        let terrain = Terrain::default();
        for radius in [2, 3, 4, 6, 12] {
            let collect = |fast: bool| {
                let mut v = View {
                    radius,
                    ..Default::default()
                };
                v.recenter(SPAWN);
                let mut out = Vec::new();
                let mut ticks = 0;
                while !v.spawned() {
                    let mut group = v.tick(&terrain);
                    if fast {
                        v.prefetch_spawn(&terrain, &mut group);
                    }
                    assert!(group.len() <= 17);
                    out.extend(group.into_iter().map(|p| p.0));
                    ticks += 1;
                }
                assert_eq!(out.last().unwrap(), &[2, 0, 0, 0, 3]);
                (out, ticks)
            };
            let (ordinary, slow_ticks) = collect(false);
            let (fast, quick_ticks) = collect(true);
            assert_eq!(ordinary, fast);
            assert!(quick_ticks < slow_ticks);
            if radius == 6 {
                assert_eq!((slow_ticks, quick_ticks), (13, 4));
            }
        }
    }

    #[test]
    fn incremental_view() {
        let mut v = View {
            radius: 2,
            ..Default::default()
        };
        let terrain = Terrain::default();
        v.recenter(SPAWN);
        assert_eq!(v.pending.len(), 13);
        assert_eq!(v.tick(&terrain).len(), 4);
        v.tick(&terrain);
        assert_eq!(v.tick(&terrain).last().unwrap().0, [2, 0, 0, 0, 3]);
        assert_eq!(v.tick(&terrain).len(), 1);
        assert!(v.tick(&terrain).is_empty());
        v.recenter([-1, 4, 0]);
        assert_eq!(v.center, (-1, 0));
        assert_eq!(v.pending.len(), 5);
    }
}
