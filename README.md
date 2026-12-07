# segment-index

An immutable disk index for unique 64-bit keys and 64-bit values. A builder consumes a stream and publishes one file. Readers pin that file by handle, search an on-disk directory of block minima, and stream inclusive ranges in order. The Rust crate and CLI have zero third-party dependencies.

The storage problem is how to keep a large ordered index searchable within a fixed application memory budget while another process replaces it. The evaluation problem is how to catch a plausible wrong answer at a block boundary, distinguish it from a damaged file, and show that the tests actually detect both.

[Storage and publication](#storage-and-publication) · [Experimental results](#experimental-results) · [Evidence and reproduction](#evidence-and-reproduction)

## Build and use

Install rustup and the native linker for your host. The repository selects Rust 1.91.1 and commits Cargo.lock. The verification and experiment scripts also use Python 3.10 or newer with the standard library.

```sh
git clone https://github.com/yunuskula/segment-index.git
cd segment-index
cargo build --locked --release
```

The following commands use a POSIX shell or Git Bash. Each input line holds two unsigned decimal integers separated by ASCII whitespace. The input limit is 128 bytes per line including the terminator.

```sh
printf '30 300\n10 100\n20 200\n' | cargo run --quiet --release --locked -- build sample.seg 128 4096
cargo run --quiet --release --locked -- get sample.seg 20
cargo run --quiet --release --locked -- range sample.seg 15 30
cargo run --quiet --release --locked -- verify sample.seg
```

The lookup prints `200`. The range emits tab-separated rows `20 200` and `30 300`. Verification prints `3 records`. A missing key prints `missing` and exits successfully. Malformed input, invalid files and I/O errors produce a diagnostic and a failing exit status.

`build FILE BLOCK_ROWS` accepts strictly increasing keys. Supplying `RUN_ROWS` enables external sorting and bounds each in-memory run. Both modes reject duplicate keys, including duplicates that land in different merge passes. Block capacity is 1 through 65,536. The engine accepts empty input and the full u64 key space.

For repeated queries, open once and reuse a handle. Returning an error from the range callback stops iteration.

```rust
use segment_index::Index;
use std::{io, path::Path};

fn read(path: &Path) -> io::Result<()> {
    let mut index = Index::open(path)?;
    let value = index.get(20)?;
    index.range(15, 30, |(key, payload)| {
        println!("{key} {payload}");
        Ok(())
    })?;
    println!("lookup = {value:?}");
    Ok(())
}
```

## Storage and publication

```mermaid
flowchart LR
    U[Unsorted pairs] --> R[Bounded sorted runs]
    R --> M[Eight-way merge]
    M --> W[Sorted builder]
    S[Sorted pairs] --> W
    W --> P[Staged blocks and fence spool]
    P --> C[Finalize header and sync candidate]
    C --> A[Rename over destination]
    A --> O[Open one handle and validate]
    O --> F[Binary search on disk fences]
    F --> B[Search one block or visit successive blocks]
```

Each block carries its ordinal-bound CRC and each fence carries a separate CRC. Opening checks the exact length, all checksums, fence alignment and global key order. A block cache holds one page. A reader opened before replacement can continue to read the previous generation. Scratch files left by a terminated writer are outside the read path.

The format fixes record widths so a reader can calculate block offsets without loading a table into memory. It stores a 32-byte header, 16 bytes per key/value record, a 4-byte CRC per data block and a 12-byte fence per block. Each fence holds the first key and its own CRC. For $N$ records and $M$ blocks, the exact file length is $32 + 16N + 16M$ bytes. Binding each block and fence checksum to its ordinal detects accidental relocation. CRCs do not authenticate a snapshot. [Binary specification](docs/format.md)

### Work and memory costs

Let $B$ be the block capacity in rows, $R$ the initial sort run capacity and $K$ the records returned by a range.

| Path | Cost and trade-off |
|---|---|
| Sorted build | $O(N)$ sequential work with one block buffer. Fences spill to a temporary file for later append. |
| Unsorted build | Initial sorting takes $O(N \log R)$ for multi-row runs. Each eight-way merge level processes the dataset with a bounded heap and buffered run readers. Temporary disk use is $O(N)$. The final merge streams into the sorted builder, where duplicate keys are rejected across runs. |
| Open | Full $O(N)$ verification with $O(M)$ seeks and $O(B)$ page memory. Reusing a handle amortizes this scan. |
| Query | Binary search probes $O(\log M)$ on-disk fences. A point then searches one block with $O(\log B)$ comparisons and pays $O(B)$ checksum work on a page miss. A range scans successive pages, reading $O(1 + K/B)$ pages and streaming results through a callback. |

Bounds exclude caller-owned buffers and the OS file cache. The external sorter drops its run buffer before merging. Larger pages reduce fence overhead while increasing work on a page miss. Applications with mutable records or multi-file transactions need separate coordination. [Complexity and design decisions](docs/decisions.md#complexity) · [External sorter](src/sort.rs) · [Reader](src/reader.rs)

### Snapshot visibility

The builder syncs the candidate before renaming it over the destination. A single handle pins one generation, and successful competing builders publish in last-rename-wins order. A stopped writer before rename leaves the old snapshot visible, while a stop immediately after rename leaves the replacement visible. On Unix the builder syncs the parent directory after rename. A failure at that step can leave the new file visible with uncertain durability. Process-kill tests cover visibility on a running host. Power loss and network filesystems are outside the tested contract. [Publication code](src/build.rs) · [Crash witnesses](src/build/crash.rs) · [Filesystem assumptions](docs/decisions.md#one-immutable-file-per-published-snapshot)

## Experimental results

The table reports medians across three seeds on Windows 11 x86-64, using regular keys and uniformly sampled ranks. Peak is the whole worker's lifetime high-water working set. Point p50 and p99 are medians of within-trial nearest-rank percentiles. Range throughput counts queries returning up to 16 rows. The build and open columns are timed separately from queries.

<!-- measured:begin -->

| Rows | Method | Build ms | Open ms | Peak MiB | Point q/s | p50 µs | p99 µs | Range q/s |
| ---: | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 4,096 | sparse | 50.91 | 12.29 | 4.68 | 18,483 | 44.30 | 160.90 | 16,199 |
| 4,096 | flat | 37.38 | 21.17 | 4.62 | 14,395 | 57.90 | 188.50 | 7,446 |
| 4,096 | btree | 0.87 | 0.00 | 4.71 | 1,797,122 | 0.30 | 0.70 | 1,369,900 |
| 65,536 | sparse | 68.73 | 36.45 | 4.68 | 12,160 | 63.40 | 286.80 | 14,337 |
| 65,536 | flat | 40.97 | 23.46 | 4.61 | 12,525 | 75.20 | 187.30 | 6,580 |
| 65,536 | btree | 16.16 | 0.00 | 7.05 | 1,099,656 | 0.70 | 1.30 | 893,621 |
| 524,288 | sparse | 180.44 | 153.53 | 4.68 | 9,016 | 94.40 | 315.20 | 8,463 |
| 524,288 | flat | 79.86 | 21.80 | 4.62 | 6,701 | 125.10 | 366.40 | 4,948 |
| 524,288 | btree | 117.45 | 0.00 | 23.39 | 621,925 | 1.10 | 1.90 | 569,395 |

<!-- measured:end -->

The disk baselines have different startup costs. The sparse engine verifies every record on open and reads one data page at a time during queries. The flat baseline opens a packed file and binary-searches records directly. Sparse point throughput trails flat at 65,536 rows in the displayed workload, then leads at 524,288 rows while taking longer to open. Repeated queries can amortize that validation cost. The B-tree is a faster in-memory baseline with a higher peak working set at the largest size and no persistence step. [Per-trial observations](benchmarks/results/trials.csv)

The timed build uses already sorted input. External-merge correctness has differential test coverage, while this matrix provides no external-sort performance measurement. Queries ran on one thread under normal OS caching. Cold-device tails and storage used by the OS file cache were outside the measurement. [Benchmark protocol](benchmarks/README.md) · [Recorded environment](benchmarks/results/environment.json)

The [individual trials](benchmarks/results/trials.csv) include clustered key spacing, hotspot queries and range latency tails. The [experiment protocol](benchmarks/README.md) describes trial order, memory accounting, cache state and reruns. CI recomputes the displayed table from the committed observations.

## Evidence and reproduction

| Failure mode | Executable evidence |
| --- | --- |
| Wrong predecessor, endpoint, gap or permutation behavior | Deterministic generated cases compare both builders byte-for-byte, point queries against a BTreeMap, and ranges against filtered rows. [Rust suite](tests/engine.rs) |
| Encoder and decoder share a format mistake | Independent Python encoder, dictionary model and real CLI exchange images and query results. Checksummed but invalid fixtures exercise semantic validation. [Oracle](reference/model.py) and [wire tests](tests/wire.py) |
| Corruption, truncation or replacement races | Every byte position is flipped and every proper prefix is tried on a small fixture. Concurrent readers check immutable generations. [Storage tests](tests/engine.rs) |
| Writer stops during publication | A parent kills a real child paused at three publication boundaries and reopens the destination. [Crash tests](src/build/crash.rs) |
| Tests accept a plausible incorrect implementation | Calibration compiles three isolated mutations and requires each named witness to pass on the original and fail on the mutant. [Calibration](tests/calibrate.py) |

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked
python tests/wire.py target/debug/segment-index
python tests/calibrate.py
python benchmarks/claims.py
```

On Windows use the executable filename `target/debug/segment-index.exe`. The [CI workflow](.github/workflows/ci.yml) runs the checks and a benchmark smoke test on Linux and Windows. The mutation harness uses temporary copies of the Rust sources. Its score covers the three listed faults. The fixed seed corpus makes failures replayable and does not exhaust all possible inputs.

## Authorship and license

OpenAI Codex contributed the original implementation, reference model, tests, experiment harness and technical writing, and ran the verification and benchmark commands. The checked-in measurements come from those executable trials. The project uses the [MIT license](LICENSE).
