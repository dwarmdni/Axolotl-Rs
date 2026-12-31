//! Export Overworld records from a disposable copy of a stopped BDS database.
//! DB::open may recover logs and compact tables. Never open the original.
#[path = "../src/bedrock/terrain/deflate.rs"]
mod deflate;
use anyhow::{ensure, Result};
use rusty_leveldb::{CompressorList, LdbIterator, Options, DB};
use std::{
    io::{self, Write},
    path::Path,
    rc::Rc,
};

fn main() -> Result<()> {
    let path = Path::new("snapshot");
    ensure!(
        path.join("CURRENT").is_file(),
        "missing temporary BDS snapshot"
    );
    let mut compressors = CompressorList::default();
    compressors.set_with_id(4, deflate::RawDeflate);
    let mut db = DB::open(
        path,
        Options {
            compressor_list: Rc::new(compressors),
            create_if_missing: false,
            paranoid_checks: true,
            ..Default::default()
        },
    )?;
    let mut iter = db.new_iter()?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    while let Some((k, v)) = iter.next() {
        if k.len() >= 9 && matches!(&k[8..], [0x2b | 0x31 | 0x36] | [0x2f, _]) {
            out.write_all(&[k.len() as u8])?;
            out.write_all(&k)?;
            out.write_all(&(v.len() as u32).to_le_bytes())?;
            out.write_all(&v)?;
        }
    }
    out.flush()?;
    Ok(())
}
