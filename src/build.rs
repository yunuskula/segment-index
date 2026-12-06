use crate::format::{HEADER, Layout, MAX_BLOCK, checksum, encode};
use crate::{Record, argument, invalid};
use std::fs::{self, File};
use std::io::{self, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
mod crash;

static NEXT: AtomicU64 = AtomicU64::new(0);
pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
pub(crate) struct Scratch(pub(crate) PathBuf);
impl Scratch {
    pub(crate) fn create(dest: &Path) -> io::Result<Self> {
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent(dest).join(format!(".segment-work-{}-{id}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Stream strictly increasing keys into an atomically replaced snapshot.
/// An iterator error or invalid input before the rename preserves the prior snapshot.
pub fn build_sorted(
    dest: &Path,
    stride: u32,
    rows: impl IntoIterator<Item = io::Result<Record>>,
) -> io::Result<()> {
    publish(dest, stride, rows, |_| {})
}

fn publish(
    dest: &Path,
    stride: u32,
    rows: impl IntoIterator<Item = io::Result<Record>>,
    phase: impl Fn(&str),
) -> io::Result<()> {
    if !(1..=MAX_BLOCK).contains(&stride) {
        return Err(argument("block capacity must be 1..=65536"));
    }
    let scratch = Scratch::create(dest)?;
    let candidate = scratch.0.join("candidate");
    let fences = scratch.0.join("fences");
    let mut data = BufWriter::new(File::create_new(&candidate)?);
    let mut directory = BufWriter::new(File::create_new(&fences)?);
    data.write_all(&[0; HEADER as usize])?;
    let capacity = stride as usize * 16;
    let mut block = Vec::with_capacity(capacity);
    let mut count = 0u64;
    let mut ordinal = 0u64;
    let mut last = None;
    for row in rows {
        let (key, value) = row?;
        if last.is_some_and(|prev| prev >= key) {
            return Err(invalid("keys must be strictly increasing"));
        }
        last = Some(key);
        block.extend_from_slice(&encode((key, value)));
        count = count
            .checked_add(1)
            .ok_or_else(|| invalid("too many records"))?;
        if block.len() == capacity {
            flush_block(&mut data, &mut directory, ordinal, &block)?;
            block.clear();
            ordinal += 1;
        }
    }
    if !block.is_empty() {
        flush_block(&mut data, &mut directory, ordinal, &block)?;
    }
    let layout = Layout::new(stride, count)?;
    directory.flush()?;
    drop(directory);
    io::copy(&mut File::open(fences)?, &mut data)?;
    data.rewind()?;
    data.write_all(&layout.header())?;
    data.flush()?;
    phase("written");
    data.get_ref().sync_all()?;
    drop(data);
    phase("synced");
    fs::rename(&candidate, dest)?;
    phase("renamed");
    #[cfg(unix)]
    File::open(parent(dest))?.sync_all()?;
    Ok(())
}

fn flush_block(
    data: &mut impl Write,
    directory: &mut impl Write,
    ordinal: u64,
    block: &[u8],
) -> io::Result<()> {
    let id = ordinal.to_le_bytes();
    data.write_all(block)?;
    data.write_all(&checksum(&[&id, block]).to_le_bytes())?;
    directory.write_all(&block[..8])?;
    directory.write_all(&checksum(&[&id, &block[..8]]).to_le_bytes())
}
