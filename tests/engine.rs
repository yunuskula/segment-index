use segment_index::{Index, Record, build_sorted, build_unsorted};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

static IDS: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "segment-tests-{}-{}",
            std::process::id(),
            IDS.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("index")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn build(path: &Path, rows: &[Record], stride: u32) {
    build_sorted(path, stride, rows.iter().copied().map(Ok)).unwrap();
}
fn scan(idx: &mut Index, lo: u64, hi: u64) -> Vec<Record> {
    let mut result = Vec::new();
    idx.range(lo, hi, |r| {
        result.push(r);
        Ok(())
    })
    .unwrap();
    result
}
fn random(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *seed ^ (*seed >> 29)
}
// Independent specification: standard ordered map over generated input, with
// inclusive filtering expressed independently of the on-disk search algorithm.
#[test]
fn generated_snapshots_agree_with_model() {
    let f = Fixture::new();
    for case in 0..48u64 {
        let mut seed = case;
        let mut model = BTreeMap::new();
        for _ in 0..random(&mut seed) % 112 {
            model.insert(random(&mut seed) % 257, random(&mut seed));
        }
        model.insert(0, random(&mut seed));
        model.insert(u64::MAX, random(&mut seed));
        let sorted: Vec<_> = model.iter().map(|(&k, &v)| (k, v)).collect();
        let mut shuffled = sorted.clone();
        for i in (1..shuffled.len()).rev() {
            shuffled.swap(i, random(&mut seed) as usize % (i + 1));
        }
        let stride = (random(&mut seed) % 19 + 1) as u32;
        let unsorted = f.0.join("unsorted");
        build_unsorted(
            &unsorted,
            stride,
            (case % 11 + 1) as usize,
            shuffled.into_iter().map(Ok),
        )
        .unwrap();
        build(&f.file(), &sorted, stride);
        assert_eq!(
            fs::read(unsorted).unwrap(),
            fs::read(f.file()).unwrap(),
            "seed {case}"
        );
        let mut index = Index::open(&f.file()).unwrap();
        for key in (0..260).chain([u64::MAX - 1, u64::MAX]) {
            assert_eq!(
                index.get(key).unwrap(),
                model.get(&key).copied(),
                "seed {case}, key {key}"
            );
        }
        for _ in 0..16 {
            let lo = random(&mut seed) % 259;
            let hi = random(&mut seed) % 259;
            let expected: Vec<_> = sorted
                .iter()
                .copied()
                .filter(|r| lo <= r.0 && r.0 <= hi)
                .collect();
            assert_eq!(
                scan(&mut index, lo, hi),
                expected,
                "seed {case} bounds {lo} {hi}"
            );
        }
    }
}
#[test]
fn fence_and_endpoint_witnesses() {
    let f = Fixture::new();
    let rows = [(1, 4), (3, 9), (7, 16), (9, 25), (u64::MAX, 36)];
    build(&f.file(), &rows, 2);
    let mut idx = Index::open(&f.file()).unwrap();
    for (k, v) in rows {
        assert_eq!(idx.get(k).unwrap(), Some(v));
    }
    assert_eq!(scan(&mut idx, 7, 7), [(7, 16)]);
    assert_eq!(scan(&mut idx, 9, u64::MAX), rows[3..]);
    assert_eq!(scan(&mut idx, 0, u64::MAX), rows);
    assert!(scan(&mut idx, 20, 10).is_empty());
    assert!(
        idx.range(0, 9, |_| Err(io::Error::other("consumer")))
            .is_err()
    );
    assert_eq!(idx.get(3).unwrap(), Some(9));
}
#[test]
fn malformed_build_preserves_committed_bytes() {
    let f = Fixture::new();
    build(&f.file(), &[(2, 1)], 1);
    let prior = fs::read(f.file()).unwrap();
    for rows in [vec![(1, 1), (1, 2)], vec![(2, 0), (1, 0)]] {
        assert!(build_sorted(&f.file(), 1, rows.into_iter().map(Ok)).is_err());
    }
    let scattered = (0..90).map(|x| Ok((x % 89, x)));
    assert!(build_unsorted(&f.file(), 2, 1, scattered).is_err());
    assert!(
        build_sorted(
            &f.file(),
            1,
            [Ok((1, 0)), Err(io::Error::other("upstream"))]
        )
        .is_err()
    );
    assert!(build_sorted(&f.file(), 0, []).is_err());
    assert!(build_unsorted(&f.file(), 1, 0, []).is_err());
    assert_eq!(fs::read(f.file()).unwrap(), prior);
}
#[test]
fn empty_missing_and_full_capacity() {
    let f = Fixture::new();
    assert_eq!(
        Index::open(&f.file()).err().unwrap().kind(),
        io::ErrorKind::NotFound
    );
    build(&f.file(), &[], 65536);
    let mut index = Index::open(&f.file()).unwrap();
    assert!(index.is_empty());
    assert!(scan(&mut index, 0, u64::MAX).is_empty());
    assert_eq!(index.get(0).unwrap(), None);
    build_sorted(&f.file(), 65536, (0..=65536).map(|x| Ok((x, x)))).unwrap();
    let mut index = Index::open(&f.file()).unwrap();
    assert_eq!(
        scan(&mut index, 65535, 65536),
        [(65535, 65535), (65536, 65536)]
    );
}
#[test]
fn every_truncation_and_single_byte_corruption_is_rejected() {
    let f = Fixture::new();
    build(&f.file(), &[(0, 8), (1, 3), (9, 5)], 2);
    let original = fs::read(f.file()).unwrap();
    let bad = f.0.join("damaged");
    for i in 0..original.len() {
        fs::write(&bad, &original[..i]).unwrap();
        assert!(Index::open(&bad).is_err(), "truncation {i}");
        let mut bytes = original.clone();
        bytes[i] ^= 0x80;
        fs::write(&bad, &bytes).unwrap();
        assert!(Index::open(&bad).is_err(), "corruption {i}");
    }
    let mut extra = original;
    extra.push(0);
    fs::write(&bad, extra).unwrap();
    assert!(Index::open(&bad).is_err());
}
#[test]
fn readers_pin_complete_generations() {
    let f = Fixture::new();
    let path = f.file();
    let publish = |p: &Path, g| build_sorted(p, 3, (0..48).map(|k| Ok((k, g)))).unwrap();
    publish(&path, 0);
    let barrier = Arc::new(Barrier::new(5));
    thread::scope(|s| {
        for _ in 0..4 {
            let gate = Arc::clone(&barrier);
            let path = &path;
            s.spawn(move || {
                let mut pinned = Index::open(path).unwrap();
                gate.wait();
                for _ in 0..24 {
                    let mut live = Index::open(path).unwrap();
                    let generation = live.get(0).unwrap().unwrap();
                    assert!(scan(&mut live, 0, 47).iter().all(|r| r.1 == generation));
                }
                assert_eq!(pinned.get(47).unwrap(), Some(0));
            });
        }
        barrier.wait();
        for generation in 1..=16 {
            publish(&path, generation);
        }
    });
    assert_eq!(Index::open(&path).unwrap().get(0).unwrap(), Some(16));
}
