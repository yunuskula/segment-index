# Storage and execution decisions

## One immutable file per published snapshot

The destination names the entire generation. The builder creates an exclusive scratch directory under its parent, streams blocks and a temporary fence file, appends the fences, rewrites the header, flushes buffers and syncs the candidate file. It closes the writer, renames the candidate over the destination and on Unix syncs the destination parent directory. Temporary names are never discovery inputs. Exclusive creation handles PID reuse and concurrent builders.

A reader opens one file handle, validates it and keeps it until drop. Opening the path again for the directory could mix two generations during replacement. Each concurrent reader owns its cursor and page cache. Writers need no reader lock. With competing successful replacements the last rename wins. There is no compare-and-swap API or conflict detection.

Before rename, failure leaves the old path intact or absent on first publication. After rename, an error syncing the parent on Unix means the new generation is already visible and its persistence is uncertain. On Windows, a handle held without delete sharing can cause replacement to fail. The supported setting is a local filesystem with atomic same-volume replacement. Process termination can strand a scratch directory. Operators may remove these directories once all builders have stopped.

Tests kill the child after the final flush, after file sync and immediately after rename. The former two reopen the previous generation and the last reopens the replacement. The tests exercise process death on a running OS. Power removal, network filesystems, device write-cache guarantees and durable Windows directory metadata are outside the tested contract.

## Fixed records and disk-resident fences

A u64 key and u64 value give direct block addressing, one canonical encoding and binary search inside a page without a secondary offset table. A value can hold an offset into an application's own immutable payload file. Applications must coordinate the lifetimes of external payloads themselves. Unique keys keep value selection independent of merge order. Inclusive upper bounds allow a query to include u64::MAX without an overflowing successor.

The directory keeps one first key per block. An upper-bound search finds the last fence at or below the lower query key. Below the minimum key the search starts at block zero. Within that block a lower-bound search skips smaller keys. Later pages are consumed in order until the first key beyond the upper bound or EOF. This also explains the fence-equality and endpoint mutation tests.

Selecting a larger block reduces directory probes and per-record metadata. It increases checksum and transfer work on a page miss. The library uses a single reusable page and reads fences on demand. Fully validating on open incurs a complete scan and interleaves directory seeks with page reads. Long-lived handles amortize this cost. A CLI invocation opens a fresh snapshot.

## Eight-way external merge

A sorted input needs one data page plus buffered outputs. The writer spills fences sequentially so its memory footprint is independent of the number of pages. Unsorted ingestion fills a bounded array, sorts it in place, then writes each run as packed pairs. Run names derive from their pass and ordinal, avoiding a list proportional to the number of runs. Each merge holds at most eight buffered inputs and a min-heap with one head per input. The last merge streams into the sorted builder, which also rejects duplicates spanning runs.

The caller controls the run capacity in records. File buffers, a page and small allocator overhead are additional costs. Intermediate runs are local temporary files. Their contents assume a trustworthy scratch filesystem. The final snapshot carries end-to-end structural checks as described in [the format specification](format.md).

## Complexity

Let N be records, B block capacity, M = ceil(N/B), R records per run, F = 8, and K returned records. Bounds exclude caller-owned input, output and the OS file cache.

| Operation | CPU and I/O | Engine-owned memory |
| --- | --- | --- |
| Sorted build | O(N) work and sequential bytes, plus a header seek | O(B) |
| Unsorted build | O(N log R) initial sorting plus O(N log F) work per merge level. Up to ceil(log base F of ceil(N/R)) merge levels for multiple runs | O(R + B + F buffered inputs) |
| Open | O(N) work, O(M) seeks | O(B) |
| Point, page miss | O(log M) disk fence probes, one data page, O(B) checksum work and O(log B) comparisons | O(B) |
| Inclusive range | O(log M) fence probes, O(1 + K/B) pages, O(B + K + log B) in-page work | O(B) excluding the consumer |

The final segment takes exactly 32 + 16N + 16M bytes. Sorted build adds a 12M-byte fence spool while constructing the segment. Unsorted build also requires O(N) temporary disk space. Replacing a snapshot can keep the previous file's storage live until existing readers close their handles.
