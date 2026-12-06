use crate::{Record, invalid};
use std::io::{self, Read};

pub(crate) const HEADER: u64 = 32;
pub(crate) const MAX_BLOCK: u32 = 65_536;
const MAGIC: &[u8; 8] = b"SGIDX001";
const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = (value >> 1) ^ ((0u32.wrapping_sub(value & 1)) & 0xedb88320);
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}
const CRC: [u32; 256] = crc_table();

pub(crate) fn checksum(parts: &[&[u8]]) -> u32 {
    let mut sum = u32::MAX;
    for &part in parts {
        for &byte in part {
            sum = CRC[((sum as u8) ^ byte) as usize] ^ (sum >> 8);
        }
    }
    !sum
}
pub(crate) fn word(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes[..8].try_into().unwrap())
}
pub(crate) fn pair(bytes: &[u8]) -> Record {
    (word(bytes), word(&bytes[8..]))
}
pub(crate) fn encode((key, value): Record) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&key.to_le_bytes());
    bytes[8..].copy_from_slice(&value.to_le_bytes());
    bytes
}
pub(crate) fn check_tag(tag: &[u8], parts: &[&[u8]]) -> io::Result<()> {
    if tag != checksum(parts).to_le_bytes() {
        return Err(invalid("checksum mismatch"));
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub(crate) stride: u32,
    pub(crate) count: u64,
    pub(crate) blocks: u64,
    pub(crate) directory: u64,
    pub(crate) length: u64,
}
impl Layout {
    pub(crate) fn new(stride: u32, count: u64) -> io::Result<Self> {
        if !(1..=MAX_BLOCK).contains(&stride) {
            return Err(invalid("invalid block capacity"));
        }
        let blocks = count.div_ceil(u64::from(stride));
        let directory = u128::from(HEADER) + u128::from(count) * 16 + u128::from(blocks) * 4;
        let length = directory + u128::from(blocks) * 12;
        let length = u64::try_from(length).map_err(|_| invalid("segment length overflows"))?;
        Ok(Self {
            stride,
            count,
            blocks,
            directory: directory as u64,
            length,
        })
    }
    pub(crate) fn offset(self, block: u64) -> u64 {
        HEADER + block * (u64::from(self.stride) * 16 + 4)
    }
    pub(crate) fn records(self, block: u64) -> usize {
        (self.count - block * u64::from(self.stride)).min(u64::from(self.stride)) as usize
    }
    pub(crate) fn header(self) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..12].copy_from_slice(&self.stride.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.count.to_le_bytes());
        let tag = checksum(&[&bytes[..28]]);
        bytes[28..].copy_from_slice(&tag.to_le_bytes());
        bytes
    }
    pub(crate) fn read(reader: &mut impl Read) -> io::Result<Self> {
        let mut bytes = [0; 32];
        reader.read_exact(&mut bytes)?;
        if &bytes[..8] != MAGIC || bytes[12..16] != [0; 4] || bytes[24..28] != [0; 4] {
            return Err(invalid("unknown segment format or flags"));
        }
        check_tag(&bytes[28..], &[&bytes[..28]])?;
        Self::new(
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()),
            word(&bytes[16..]),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iso_hdlc_check_vector() {
        assert_eq!(checksum(&[b"123", b"456789"]), 0xcbf43926);
    }
}
