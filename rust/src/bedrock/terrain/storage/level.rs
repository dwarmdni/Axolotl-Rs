//! Mutable fields of the v1 world header. Preserve all other NBT verbatim.
use crate::bedrock::{atomic_write, environment::Environment, wire::Reader};
use anyhow::{ensure, Context, Result};
use openssl::sha::sha256;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const MARKER: &str = ".axolotl-rs-flat-v1";

pub(super) struct Level {
    path: PathBuf,
    marker: PathBuf,
    bytes: Vec<u8>,
    spawn: [usize; 3],
    difficulty: usize,
    time: usize,
    played: usize,
}

fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

impl Level {
    pub fn prepare(
        dir: &Path,
        name: &str,
        new: bool,
        env: &mut Environment,
        marker_name: &str,
    ) -> Result<Self> {
        let path = dir.join("level.dat");
        let marker = dir.join(marker_name);
        let bytes = if new {
            level_dat(name, *env, marker_name != MARKER)?
        } else {
            ensure!(
                !path.is_symlink() && !marker.is_symlink(),
                "unsafe world metadata"
            );
            let data = fs::read(&path)?;
            Self::check_marker(&marker, &data)?;
            data
        };

        // The v1 writer groups all TAG_Int and TAG_Long fields at the front.
        let mut r = Reader(&bytes);
        ensure!(
            r.take(4)? == 10i32.to_le_bytes(),
            "unsupported level version"
        );
        let size = u32::from_le_bytes(r.take(4)?.try_into()?) as usize;
        ensure!(
            size == r.0.len() && r.take(3)? == [10, 0, 0],
            "bad level header"
        );
        let mut spawn = [None; 3];
        let (mut difficulty, mut time, mut played) = (None, None, None);
        loop {
            let width = match r.byte()? {
                3 => 4,
                4 => 8,
                _ => break,
            };
            let len = u16::from_le_bytes(r.take(2)?.try_into()?) as usize;
            let key = r.take(len)?;
            let offset = bytes.len() - r.0.len();
            let value = r.take(width)?;
            match key {
                b"Difficulty" => {
                    let n = i32::from_le_bytes(value.try_into()?);
                    ensure!((0..=3).contains(&n), "invalid difficulty");
                    env.difficulty = n as u8;
                    difficulty = Some(offset);
                }
                b"SpawnX" | b"SpawnY" | b"SpawnZ" => {
                    let axis = (key[5] - b'X') as usize;
                    env.spawn[axis] = i32::from_le_bytes(value.try_into()?);
                    spawn[axis] = Some(offset);
                }
                b"RandomSeed" if width == 8 => env.seed = i64::from_le_bytes(value.try_into()?),
                b"Time" => {
                    env.time = i64::from_le_bytes(value.try_into()?);
                    time = Some(offset);
                }
                b"LastPlayed" if width == 8 => played = Some(offset),
                _ => {}
            }
        }
        let [Some(x), Some(y), Some(z)] = spawn else {
            anyhow::bail!("missing spawn coordinates")
        };
        ensure!(
            crate::bedrock::world::valid_spawn(env.spawn),
            "invalid world spawn"
        );
        Ok(Self {
            spawn: [x, y, z],
            path,
            marker,
            bytes,
            difficulty: difficulty.context("missing Difficulty")?,
            time: time.context("missing Time")?,
            played: played.context("missing LastPlayed")?,
        })
    }

    pub fn create(&self) -> Result<()> {
        atomic_write(&self.path, &self.bytes, false)?;
        atomic_write(&self.marker, &sha256(&self.bytes), false)
    }

    fn check_marker(marker: &Path, bytes: &[u8]) -> Result<()> {
        let hashes = fs::read(marker)?;
        let current = sha256(bytes);
        ensure!(
            matches!(hashes.len(), 32 | 64) && hashes.as_chunks::<32>().0.contains(&current),
            "external change to level.dat, refusing write"
        );
        Ok(())
    }

    pub fn verify(&self) -> Result<()> {
        ensure!(
            fs::read(&self.path)? == self.bytes,
            "external change to level.dat, refusing write"
        );
        Self::check_marker(&self.marker, &self.bytes)
    }

    pub fn save(&mut self, env: Environment) -> Result<()> {
        self.verify()?;
        let mut next = self.bytes.clone();
        for (offset, value) in self.spawn.into_iter().zip(env.spawn) {
            next[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        next[self.time..self.time + 8].copy_from_slice(&env.time.to_le_bytes());
        next[self.difficulty..self.difficulty + 4]
            .copy_from_slice(&i32::from(env.difficulty).to_le_bytes());
        next[self.played..self.played + 8].copy_from_slice(&now()?.to_le_bytes());
        let hash = sha256(&next);
        if next != self.bytes {
            // Either revision is valid if interrupted between atomic renames.
            atomic_write(&self.marker, &[sha256(&self.bytes), hash].concat(), true)?;
            atomic_write(&self.path, &next, true)?;
            self.bytes = next;
        }
        atomic_write(&self.marker, &hash, true)
    }
}

fn level_dat(name: &str, env: Environment, bds: bool) -> Result<Vec<u8>> {
    fn string(value: &str) -> Vec<u8> {
        let mut data = (value.len() as u16).to_le_bytes().to_vec();
        data.extend(value.bytes());
        data
    }
    ensure!(name.len() <= u16::MAX as usize, "world name too long");
    let mut nbt = vec![10, 0, 0];
    let mut tag = |kind: u8, key: &str, value: &[u8]| {
        nbt.push(kind);
        nbt.extend(string(key));
        nbt.extend_from_slice(value);
    };
    for (k, v) in [
        ("DayCycleStopTime", -1i32),
        ("Difficulty", i32::from(env.difficulty)),
        ("GameType", 0),
        ("Generator", if bds { 1 } else { 2 }),
        (
            "NetworkVersion",
            if bds {
                crate::network::PROTOCOL as i32
            } else {
                2168
            },
        ),
        ("SpawnX", env.spawn[0]),
        ("SpawnY", env.spawn[1]),
        ("SpawnZ", env.spawn[2]),
        ("StorageVersion", 10),
        ("lightningTime", 0),
        ("rainTime", 0),
    ] {
        tag(3, k, &v.to_le_bytes());
    }
    let now = now()?;
    for (k, v) in [
        ("LastPlayed", now),
        ("RandomSeed", env.seed as u64),
        ("Time", env.time as u64),
        ("PMMPDataVersion", 1),
    ] {
        tag(4, k, &v.to_le_bytes());
    }
    for k in [
        "ForceGameType",
        "eduLevel",
        "immutableWorld",
        "texturePacksRequired",
    ] {
        tag(1, k, &[0])
    }
    for k in [
        "falldamage",
        "firedamage",
        "hasBeenLoadedInCreative",
        "pvp",
        "spawnMobs",
        "commandsEnabled",
    ] {
        tag(1, k, &[1])
    }
    for k in ["rainLevel", "lightningLevel"] {
        tag(5, k, &[0; 4])
    }
    for (k, v) in [
        ("LevelName", name),
        ("generatorName", if bds { "bds" } else { "flat" }),
        (
            "generatorOptions",
            if bds { "" } else { "2;bedrock,2xdirt,grass;1;" },
        ),
    ] {
        tag(8, k, &string(v));
    }
    let mut versions = vec![3, 5, 0, 0, 0];
    for n in [1i32, 26, if bds { 70 } else { 44 }, 3, 0] {
        versions.extend(n.to_le_bytes())
    }
    tag(9, "lastOpenedWithVersion", &versions);
    nbt.push(0);
    let mut data = 10i32.to_le_bytes().to_vec();
    data.extend((nbt.len() as u32).to_le_bytes());
    data.extend(nbt);
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_save_accepts_only_either_expected_revision() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("axolotl-meta-{}", getrandom::u64().unwrap()));
        fs::create_dir(&dir)?;
        let mut env = Environment::new(12, 2);
        let mut level = Level::prepare(&dir, "world", true, &mut env, MARKER)?;
        level.create()?;
        let old = level.bytes.clone();
        env.time_command("stop").unwrap();
        env.time = 24000;
        env.difficulty = 3;
        level.save(env)?;
        let next = level.bytes.clone();
        assert_eq!(fs::read(&level.marker)?, sha256(&next));
        fs::write(&level.marker, [sha256(&old), sha256(&next)].concat())?;
        for (bytes, time, difficulty) in [(&old, 12, 2), (&next, 24000, 3)] {
            fs::write(&level.path, bytes)?;
            let mut restored = Environment::new(0, 0);
            Level::prepare(&dir, "world", false, &mut restored, MARKER)?;
            assert_eq!(restored.time, time);
            assert_eq!(restored.difficulty, difficulty);
            restored.tick();
            assert_eq!(restored.time, time + 1);
        }
        fs::write(&level.path, b"external")?;
        assert!(level.save(env).is_err());
        assert!(Level::prepare(&dir, "world", false, &mut env, MARKER).is_err());
        assert_eq!(fs::read(&level.path)?, b"external");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
