use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use rusty_leveldb::Compressor;
use std::io::{Read, Write};

pub struct RawDeflate;
impl Compressor for RawDeflate {
    fn encode(&self, block: Vec<u8>) -> rusty_leveldb::Result<Vec<u8>> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&block)?;
        Ok(encoder.finish()?)
    }
    fn decode(&self, block: Vec<u8>) -> rusty_leveldb::Result<Vec<u8>> {
        let mut data = Vec::new();
        DeflateDecoder::new(&block[..])
            .take(8_388_609)
            .read_to_end(&mut data)?;
        if data.len() > 8_388_608 {
            return Err(std::io::Error::other("oversized LevelDB block").into());
        }
        Ok(data)
    }
}
