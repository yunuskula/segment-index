use crate::format::{Layout, check_tag, pair, word};
use crate::{Record, invalid};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// A validated snapshot with a private cursor and a single decoded-block cache.
/// Open an independent handle per concurrent reader.
pub struct Index {
    file: File,
    layout: Layout,
    page: Vec<u8>,
    cached: Option<u64>,
}
impl Index {
    /// Validate the entire file through one handle, including ordering and fences.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let layout = Layout::read(&mut file)?;
        if file.metadata()?.len() != layout.length {
            return Err(invalid("segment length mismatch"));
        }
        let mut index = Self {
            file,
            layout,
            page: Vec::new(),
            cached: None,
        };
        let mut previous = None;
        for id in 0..layout.blocks {
            let fence = index.fence(id)?;
            index.load(id)?;
            if word(&index.page) != fence {
                return Err(invalid("fence differs from first key"));
            }
            for row in index.page.chunks_exact(16) {
                let key = word(row);
                if previous.is_some_and(|last| last >= key) {
                    return Err(invalid("unordered segment"));
                }
                previous = Some(key);
            }
        }
        Ok(index)
    }
    pub fn len(&self) -> u64 {
        self.layout.count
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn fence(&mut self, id: u64) -> io::Result<u64> {
        self.file
            .seek(SeekFrom::Start(self.layout.directory + id * 12))?;
        let mut bytes = [0; 12];
        self.file.read_exact(&mut bytes)?;
        check_tag(&bytes[8..], &[&id.to_le_bytes(), &bytes[..8]])?;
        Ok(word(&bytes))
    }
    fn load(&mut self, id: u64) -> io::Result<()> {
        if self.cached == Some(id) {
            return Ok(());
        }
        self.cached = None;
        self.page.resize(self.layout.records(id) * 16, 0);
        self.file.seek(SeekFrom::Start(self.layout.offset(id)))?;
        self.file.read_exact(&mut self.page)?;
        let mut tag = [0; 4];
        self.file.read_exact(&mut tag)?;
        check_tag(&tag, &[&id.to_le_bytes(), &self.page])?;
        self.cached = Some(id);
        Ok(())
    }
    /// Last fence at or below key. Clamp a predecessor underflow to the first block.
    fn locate(&mut self, key: u64) -> io::Result<u64> {
        let (mut lo, mut hi) = (0, self.layout.blocks);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.fence(mid)? <= key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        Ok(lo.saturating_sub(1))
    }
    fn lower_bound(&self, key: u64) -> usize {
        let (mut lo, mut hi) = (0, self.page.len() / 16);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if word(&self.page[mid * 16..]) < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
    pub fn get(&mut self, key: u64) -> io::Result<Option<u64>> {
        if self.is_empty() {
            return Ok(None);
        }
        let id = self.locate(key)?;
        self.load(id)?;
        Ok(self.page[self.lower_bound(key) * 16..]
            .get(..16)
            .map(pair)
            .and_then(|(found, value)| (key == found).then_some(value)))
    }
    /// Visit [low, high] in key order. Callback errors immediately stop the scan.
    pub fn range(
        &mut self,
        low: u64,
        high: u64,
        mut visit: impl FnMut(Record) -> io::Result<()>,
    ) -> io::Result<()> {
        if low > high || self.is_empty() {
            return Ok(());
        }
        let first = self.locate(low)?;
        for id in first..self.layout.blocks {
            self.load(id)?;
            let start = if id == first {
                self.lower_bound(low) * 16
            } else {
                0
            };
            for bytes in self.page[start..].chunks_exact(16) {
                let row = pair(bytes);
                if row.0 > high {
                    return Ok(());
                }
                visit(row)?;
            }
        }
        Ok(())
    }
}
