//! Decode a stopped, disposable BDS world. Convert little-endian NBT and
//! disk palettes to Bedrock network form, preserving layer order and indices.
use super::{Coords, Packet, Reader};
use anyhow::{bail, ensure, Context, Result};
use flate2::read::ZlibDecoder;
use rusty_leveldb::{CompressorList, Options, DB};
use std::{collections::HashMap, fs, io::Read, path::Path, rc::Rc, sync::LazyLock};

static IDS: LazyLock<HashMap<Vec<u8>, i32>> = LazyLock::new(|| {
    let mut raw = Vec::new();
    ZlibDecoder::new(&include_bytes!("../../../../protocol/2259/bds_states.zlib")[..])
        .read_to_end(&mut raw)
        .unwrap();
    let mut r = Reader(&raw);
    let mut ids = HashMap::new();
    while !r.0.is_empty() {
        ids.insert(r.bytes().unwrap().to_owned(), ids.len() as i32);
    }
    assert_eq!(ids.len(), 25047);
    ids
});

fn int(r: &mut Reader<'_>) -> Result<i32> {
    Ok(i32::from_le_bytes(r.take(4)?.try_into()?))
}

fn text<'a>(r: &mut Reader<'a>) -> Result<&'a [u8]> {
    let n = u16::from_le_bytes(r.take(2)?.try_into()?);
    r.take(n.into())
}

fn payload(tag: u8, r: &mut Reader<'_>, out: &mut Packet, depth: u8) -> Result<()> {
    ensure!(depth < 64, "NBT nesting limit exceeded");
    match tag {
        1 | 2 | 5 | 6 => out.raw(r.take([0, 1, 2, 0, 0, 4, 8][tag as usize])?),
        3 => out.int(int(r)?),
        4 => {
            let n = i64::from_le_bytes(r.take(8)?.try_into()?);
            out.ulong(((n << 1) ^ (n >> 63)) as u64);
        }
        8 => out.bytes(text(r)?),
        7 | 9 | 11 | 12 => {
            let item = match tag {
                7 => 1,
                11 => 3,
                12 => 4,
                _ => {
                    let t = r.byte()?;
                    out.raw(&[t]);
                    t
                }
            };
            let n = int(r)?;
            ensure!(n >= 0 && n as usize <= r.0.len(), "bad NBT array length");
            out.int(n);
            if item == 1 {
                out.raw(r.take(n as usize)?);
            } else {
                for _ in 0..n {
                    payload(item, r, out, depth + 1)?;
                }
            }
        }
        10 => loop {
            let kind = r.byte()?;
            out.raw(&[kind]);
            if kind == 0 {
                break;
            }
            out.bytes(text(r)?);
            payload(kind, r, out, depth + 1)?;
        },
        _ => bail!("unsupported NBT tag {tag}"),
    }
    Ok(())
}

fn root(r: &mut Reader<'_>) -> Result<()> {
    ensure!(r.take(3)? == [10, 0, 0], "expected unnamed NBT compound");
    Ok(())
}

// Sort state properties only. Block entity field order is preserved.
fn block(r: &mut Reader<'_>) -> Result<i32> {
    root(r)?;
    let mut name = None;
    let mut props = Vec::new();
    loop {
        let kind = r.byte()?;
        if kind == 0 {
            break;
        }
        match (kind, text(r)?) {
            (8, b"name") => name = Some(text(r)?),
            (10, b"states") => loop {
                let tag = r.byte()?;
                if tag == 0 {
                    break;
                }
                let key = text(r)?;
                let mut value = Packet::default();
                value.raw(&[tag]);
                value.bytes(key);
                payload(tag, r, &mut value, 0)?;
                props.push((key, value));
            },
            _ => payload(kind, r, &mut Packet::default(), 0)?,
        }
    }
    props.sort_unstable_by_key(|p| p.0);
    let mut key = Packet::default();
    let name = name.context("missing block name")?;
    key.bytes(name);
    for (_, v) in props {
        key.raw(&v.0);
    }
    IDS.get(&key.0)
        .copied()
        .with_context(|| format!("unknown BDS state for {}", String::from_utf8_lossy(name)))
}

fn palette(r: &mut Reader<'_>, out: &mut Packet, biome: bool) -> Result<()> {
    let header = r.byte()?;
    out.raw(&[header | 1]);
    if biome && header == 255 {
        return Ok(());
    }
    let bits = usize::from(header >> 1);
    ensure!(
        (biome || header & 1 == 0) && matches!(bits, 0..=6 | 8 | 16),
        "invalid palette header"
    );
    let mut count = 1;
    if bits != 0 {
        out.raw(r.take(4096usize.div_ceil(32 / bits) * 4)?);
        count = int(r)?;
        ensure!(
            (1..=(1 << bits).min(4096)).contains(&count),
            "bad palette length"
        );
        out.int(count);
    }
    for _ in 0..count {
        out.int(if biome { int(r)? } else { block(r)? });
    }
    Ok(())
}

pub(super) fn metadata(path: &Path, seed: i64) -> Result<[i32; 2]> {
    let raw = fs::read(path.join("level.dat"))?;
    let mut r = Reader(&raw);
    r.take(8)?;
    root(&mut r)?;
    let (mut x, mut z, mut actual, mut protocol) = (None, None, None, None);
    loop {
        let tag = r.byte()?;
        if tag == 0 {
            break;
        }
        match (tag, text(&mut r)?) {
            (3, b"SpawnX") => x = Some(int(&mut r)?),
            (3, b"SpawnZ") => z = Some(int(&mut r)?),
            (4, b"RandomSeed") => actual = Some(i64::from_le_bytes(r.take(8)?.try_into()?)),
            (3, b"NetworkVersion") => protocol = Some(int(&mut r)?),
            _ => payload(tag, &mut r, &mut Packet::default(), 0)?,
        }
    }
    ensure!(
        protocol == Some(2259) && actual == Some(seed),
        "BDS protocol or seed mismatch"
    );
    Ok([x.context("missing SpawnX")?, z.context("missing SpawnZ")?])
}

fn tiles(mut r: Reader<'_>, out: &mut Packet) -> Result<()> {
    while !r.0.is_empty() {
        root(&mut r)?;
        let mut tile = Packet(vec![10, 0]);
        let mut pos = [None; 3];
        loop {
            let tag = r.byte()?;
            tile.raw(&[tag]);
            if tag == 0 {
                break;
            }
            let k = text(&mut r)?;
            tile.bytes(k);
            if tag == 3 && matches!(k, b"x" | b"y" | b"z") {
                let n = int(&mut r)?;
                pos[usize::from(k[0] - b'x')] = Some(n);
                tile.int(n);
            } else {
                payload(tag, &mut r, &mut tile, 0)?;
            }
        }
        for n in pos {
            out.raw(&n.context("missing tile coordinate")?.to_le_bytes());
        }
        out.raw(&(tile.0.len() as u32).to_le_bytes());
        out.raw(&tile.0);
    }
    Ok(())
}

pub(super) fn open(path: &Path) -> Result<DB> {
    let mut compressors = CompressorList::default();
    compressors.set_with_id(4, super::super::deflate::RawDeflate);
    Ok(DB::open(
        path.join("db"),
        Options {
            compressor_list: Rc::new(compressors),
            create_if_missing: false,
            paranoid_checks: true,
            ..Default::default()
        },
    )?)
}

pub(super) fn chunk(db: &mut DB, (x, z): Coords) -> Result<Vec<u8>> {
    let snap = db.get_snapshot();
    let mut record = |suffix: &[u8]| {
        let key = [
            x.to_le_bytes().as_slice(),
            z.to_le_bytes().as_slice(),
            suffix,
        ]
        .concat();
        db.get_at(&snap, &key)
    };
    ensure!(
        record(&[0x36])?.as_deref() == Some(&2i32.to_le_bytes()[..]),
        "incomplete BDS chunk"
    );
    let mut out = Packet::default();
    for sy in -4..20 {
        let Some(raw) = record(&[0x2f, sy as u8])? else {
            ensure!(sy != -4, "missing bottom section");
            out.raw(&[8, 0]);
            continue;
        };
        let mut r = Reader(&raw);
        let ver = r.byte()?;
        let count = r.byte()?;
        ensure!(
            count <= 2 && (ver == 8 || (ver == 9 && r.byte()? == sy as u8)),
            "bad BDS section"
        );
        out.raw(&[8, count]);
        for _ in 0..count {
            palette(&mut r, &mut out, false)?;
        }
        r.end()?;
    }
    let raw = record(&[0x2b])?.context("missing biome data")?;
    let mut r = Reader(&raw);
    r.take(512)?;
    for _ in 0..24 {
        palette(&mut r, &mut out, true)?;
    }
    r.end()?;
    if let Some(raw) = record(&[0x31])? {
        tiles(Reader(&raw), &mut out)?;
    }
    Ok(out.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_states_and_truncated_nbt() -> Result<()> {
        let raw = b"\x0a\0\0\x08\x04\0name\x0d\0minecraft:air\x0a\x06\0states\0\0";
        assert_eq!(block(&mut Reader(raw))?, crate::bedrock::world::AIR);
        assert!(block(&mut Reader(&raw[..raw.len() - 1])).is_err());
        assert!(payload(
            9,
            &mut Reader(&[1, 255, 255, 255, 255]),
            &mut Packet::default(),
            0
        )
        .is_err());
        Ok(())
    }
}
