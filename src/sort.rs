use crate::build::Scratch;
use crate::format::{encode, pair};
use crate::{Record, argument, build_sorted};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const FAN_IN: usize = 8;
fn path(dir: &Path, pass: usize, run: usize) -> PathBuf {
    dir.join(format!("{pass}-{run}"))
}
fn next_record(reader: &mut BufReader<File>) -> io::Result<Option<Record>> {
    if reader.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut bytes = [0; 16];
    reader.read_exact(&mut bytes)?;
    Ok(Some(pair(&bytes)))
}
struct Merge {
    readers: Vec<BufReader<File>>,
    heads: BinaryHeap<Reverse<(Record, usize)>>,
}
impl Merge {
    fn open(dir: &Path, pass: usize, ids: std::ops::Range<usize>) -> io::Result<Self> {
        let mut result = Self {
            readers: Vec::new(),
            heads: BinaryHeap::new(),
        };
        for id in ids {
            let mut reader = BufReader::new(File::open(path(dir, pass, id))?);
            if let Some(row) = next_record(&mut reader)? {
                result.heads.push(Reverse((row, result.readers.len())));
            }
            result.readers.push(reader);
        }
        Ok(result)
    }
}
impl Iterator for Merge {
    type Item = io::Result<Record>;
    fn next(&mut self) -> Option<Self::Item> {
        let Reverse((row, i)) = self.heads.pop()?;
        match next_record(&mut self.readers[i]) {
            Ok(Some(next)) => self.heads.push(Reverse((next, i))),
            Ok(None) => (),
            Err(e) => return Some(Err(e)),
        }
        Some(Ok(row))
    }
}

/// External merge sort. `run_rows` limits records sorted in memory.
/// Intermediate merges open at most eight input runs. Duplicate keys are errors.
pub fn build_unsorted(
    dest: &Path,
    stride: u32,
    run_rows: usize,
    rows: impl IntoIterator<Item = io::Result<Record>>,
) -> io::Result<()> {
    if run_rows == 0 {
        return Err(argument("run capacity must be positive"));
    }
    if !(1..=crate::format::MAX_BLOCK).contains(&stride) {
        return Err(argument("invalid block capacity"));
    }
    let scratch = Scratch::create(dest)?;
    let mut input = rows.into_iter();
    let mut batch = Vec::new();
    batch
        .try_reserve_exact(run_rows)
        .map_err(|_| argument("run allocation exceeds available memory"))?;
    let mut runs = 0;
    loop {
        for row in input.by_ref().take(run_rows) {
            batch.push(row?);
        }
        if batch.is_empty() {
            break;
        }
        batch.sort_unstable();
        let mut writer = BufWriter::new(File::create_new(path(&scratch.0, 0, runs))?);
        for row in batch.drain(..) {
            writer.write_all(&encode(row))?;
        }
        writer.flush()?;
        runs += 1;
    }
    drop(batch);
    let mut pass = 0;
    while runs > FAN_IN {
        for (out, first) in (0..runs).step_by(FAN_IN).enumerate() {
            let ids = first..runs.min(first + FAN_IN);
            let mut writer = BufWriter::new(File::create_new(path(&scratch.0, pass + 1, out))?);
            for row in Merge::open(&scratch.0, pass, ids.clone())? {
                writer.write_all(&encode(row?))?;
            }
            writer.flush()?;
            for id in ids {
                fs::remove_file(path(&scratch.0, pass, id))?;
            }
        }
        runs = runs.div_ceil(FAN_IN);
        pass += 1;
    }
    build_sorted(dest, stride, Merge::open(&scratch.0, pass, 0..runs)?)
}
