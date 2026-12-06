//! One benchmark cell. The parent samples process high-water memory at checkpoints.
#![forbid(unsafe_code)]
use segment_index::{Index, Record, build_sorted};
use std::collections::BTreeMap;
use std::fs::File;
use std::hint::black_box;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

const STRIDE: u32 = 128;
fn key(rank: u64, clustered: bool) -> u64 {
    if clustered {
        (rank / 64) * 8192 + 2 * (rank % 64)
    } else {
        2 * rank
    }
}
fn value(rank: u64) -> u64 {
    rank.wrapping_mul(0x9e3779b97f4a7c15).wrapping_add(19)
}
fn digest(acc: u64, k: u64, v: u64) -> u64 {
    acc.rotate_left(7) ^ k ^ v
}
fn random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}
fn checkpoint(label: &str, ns: u128) -> io::Result<()> {
    println!("phase {label} {ns}");
    io::stdout().flush()?;
    let mut ack = String::new();
    io::stdin().read_line(&mut ack)?;
    if ack.trim() != "ok" {
        return Err(io::Error::other("missing sampler acknowledgement"));
    }
    Ok(())
}
struct Flat {
    file: File,
    n: u64,
}
impl Flat {
    fn read(&mut self) -> io::Result<Record> {
        let mut bytes = [0; 16];
        self.file.read_exact(&mut bytes)?;
        Ok((
            u64::from_le_bytes(bytes[..8].try_into().unwrap()),
            u64::from_le_bytes(bytes[8..].try_into().unwrap()),
        ))
    }
    fn lower(&mut self, key: u64) -> io::Result<u64> {
        let (mut lo, mut hi) = (0, self.n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            self.file.seek(SeekFrom::Start(mid * 16))?;
            if self.read()?.0 < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        self.file.seek(SeekFrom::Start(lo * 16))?;
        Ok(lo)
    }
}
enum Engine {
    Sparse(Index),
    Flat(Flat),
    Tree(BTreeMap<u64, u64>),
}
impl Engine {
    fn point(&mut self, k: u64) -> io::Result<Option<u64>> {
        match self {
            Self::Sparse(i) => i.get(k),
            Self::Tree(t) => Ok(t.get(&k).copied()),
            Self::Flat(f) => {
                if f.lower(k)? == f.n {
                    return Ok(None);
                }
                let (key, v) = f.read()?;
                Ok((key == k).then_some(v))
            }
        }
    }
    fn range(&mut self, lo: u64, hi: u64) -> io::Result<u64> {
        let mut sum = 0;
        match self {
            Self::Sparse(i) => i.range(lo, hi, |(k, v)| {
                sum = digest(sum, k, v);
                Ok(())
            })?,
            Self::Tree(t) => {
                for (&k, &v) in t.range(lo..=hi) {
                    sum = digest(sum, k, v);
                }
            }
            Self::Flat(f) => {
                for _ in f.lower(lo)?..f.n {
                    let (k, v) = f.read()?;
                    if k > hi {
                        break;
                    }
                    sum = digest(sum, k, v);
                }
            }
        }
        Ok(sum)
    }
}
struct Probe {
    low: u64,
    high: u64,
    expected: Option<u64>,
}
fn probes(
    n: u64,
    clustered: bool,
    hot: bool,
    range: bool,
    count: usize,
    mut state: u64,
) -> Vec<Probe> {
    (0..count)
        .map(|i| {
            let domain = if hot && i % 10 != 0 {
                (n / 100).max(1)
            } else {
                n
            };
            let rank = random(&mut state) % domain;
            let lo = key(rank, clustered);
            if range {
                let end = (rank + 15).min(n - 1);
                let sum = (rank..=end).fold(0, |s, r| digest(s, key(r, clustered), value(r)));
                Probe {
                    low: lo,
                    high: key(end, clustered),
                    expected: Some(sum),
                }
            } else {
                let miss = i % 4 == 0;
                Probe {
                    low: lo + u64::from(miss),
                    high: 0,
                    expected: (!miss).then_some(value(rank)),
                }
            }
        })
        .collect()
}
fn trial(engine: &mut Engine, work: &[Probe], range: bool) -> io::Result<()> {
    let mut times = Vec::with_capacity(work.len());
    let start = Instant::now();
    for p in work {
        let one = Instant::now();
        let actual = if range {
            Some(engine.range(black_box(p.low), black_box(p.high))?)
        } else {
            engine.point(black_box(p.low))?
        };
        times.push(one.elapsed().as_nanos());
        assert_eq!(black_box(actual), p.expected);
    }
    let elapsed = start.elapsed().as_nanos();
    times.sort_unstable();
    let quantile = |pct: usize| times[(times.len() * pct).div_ceil(100) - 1];
    println!(
        "stats {} {} {} {}",
        work.len(),
        elapsed,
        quantile(50),
        quantile(99)
    );
    Ok(())
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [method, n, distribution, seed, count, file] = args.as_slice() else {
        panic!("method rows keys seed queries file")
    };
    let n: u64 = n.parse().unwrap();
    let seed: u64 = seed.parse().unwrap();
    let count: usize = count.parse().unwrap();
    let clustered = distribution == "clustered";
    let file = Path::new(file);
    let rows = (0..n).map(|r| (key(r, clustered), value(r)));
    let start = Instant::now();
    let mut tree = BTreeMap::new();
    match method.as_str() {
        "sparse" => build_sorted(file, STRIDE, rows.map(Ok))?,
        "flat" => {
            let mut output = BufWriter::new(File::create(file)?);
            for (k, v) in rows {
                output.write_all(&k.to_le_bytes())?;
                output.write_all(&v.to_le_bytes())?;
            }
            output.flush()?;
            output.get_ref().sync_all()?;
        }
        "btree" => tree.extend(rows),
        _ => panic!("unknown method"),
    }
    checkpoint("build", start.elapsed().as_nanos())?;
    let start = Instant::now();
    let mut engine = match method.as_str() {
        "sparse" => Engine::Sparse(Index::open(file)?),
        "flat" => Engine::Flat(Flat {
            file: File::open(file)?,
            n,
        }),
        _ => Engine::Tree(tree),
    };
    checkpoint("open", start.elapsed().as_nanos())?;
    for hot in [false, true] {
        for range in [false, true] {
            let work = probes(n, clustered, hot, range, count, seed);
            trial(&mut engine, &work, range)?;
        }
    }
    checkpoint("queries", 0)
}
