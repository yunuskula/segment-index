# Experiment protocol

Build a release worker from the pinned checkout and choose a fresh output directory. The runner writes trials.csv and environment.json. The original experiment used the worker and harness from commit `2fdb073`; only documentation and evidence tooling are needed to read the results.

```sh
cargo build --release --locked --example trial
python benchmarks/run.py target/release/examples/trial rerun
python benchmarks/claims.py
```

Use `target/release/examples/trial.exe` on Windows. Append `--smoke` for the small CI matrix. To intentionally replace the published dataset, run the full experiment into `benchmarks/results`, inspect the observations, and run `python benchmarks/claims.py --write`. Running claims without options checks both coverage and the rendered README. It requires the complete matrix.

## Compared operations

| Method | Build | Open and search |
| --- | --- | --- |
| sparse | Stream sorted records into checksummed 128-row blocks, finalize, sync and replace | Full validation followed by binary search over on-disk fences and a single cached data page |
| flat | Stream the same records to a packed 16-byte-per-row file and sync | Open the file, perform a lower-bound binary search with seeks, then read candidate records |
| btree | Extend a Rust BTreeMap with the same generated pairs | Use ordered map lookup and range iteration in the same process |

The disk baselines persist their data. Only the sparse method includes validation and atomic replacement. The B-tree build includes memory allocation. Its open timing measures transfer of the existing map into the query harness. An open time of 0.00 ms denotes rounding. Dataset generation is lazy and included in each build. The benchmark times the sorted build path. External merge correctness is covered by the differential suite.

## Matrix and sampling

Three row counts (4,096, 65,536 and 524,288), two key distributions and three seeds (17, 41 and 73) give 54 fresh workers across the three methods. The runner shuffles cells with seed 251. Keys are either spaced two apart or grouped in 64-key clusters separated by gaps. The closed-form generator avoids storing the dataset in the driver.

Each worker runs 1,024 probes in each of four batches in a fixed order: uniform point, uniform range, hot point and hot range. Hot batches direct nine out of ten probes into the first one percent of ranks. Point probes alternate by a fixed schedule of one gap miss per four probes. Range probes start on a record and end 15 ranks later, clipped at EOF. Each method receives identical probes for a given cell. Every point value and ordered range digest is checked against the generator. All measurements use a single query thread.

Build and open use elapsed wall time. Per-query latency brackets the method call and any range digest. Batch time also includes timer calls, sample collection and result validation. Percentiles use nearest rank on unsummarized per-batch latencies before the worker emits a row. Throughput is queries multiplied by one billion divided by elapsed nanoseconds. The CSV preserves per-trial aggregates. Individual request traces are discarded.

The parent reads peak working set through GetProcessMemoryInfo on Windows or VmHWM on Linux at worker barriers. Each field is a cumulative high-water mark through the named phase, in bytes. This includes runtime, allocator and benchmark buffers. OS file-cache memory outside the worker is excluded. The process may retain allocated pages between phases. Each worker builds a fresh file and then queries it under normal OS caching. The protocol does not flush device caches, isolate CPU frequency, or measure cold-device tail latency.

## Reading the evidence

The first six columns identify the method, size, key layout, seed, query distribution and operation. Timings are nanoseconds and peak columns are bytes. The four rows for one worker repeat its build, open and memory readings. Aggregate build or memory across distinct workers to avoid counting the same observation four times. The README selects one key layout and query distribution for readability. All workloads remain in the CSV.

The checked-in [environment](results/environment.json) records compiler, machine class, processor, OS, worker count and workload settings. The fixed seeds reproduce datasets and query choices. Wall times and memory peaks depend on the host and filesystem.
