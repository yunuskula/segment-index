#![forbid(unsafe_code)]
use segment_index::{Index, Record, build_sorted, build_unsorted};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::str::FromStr;

const USAGE: &str = "usage: segment-index build FILE BLOCK_ROWS [RUN_ROWS] | get FILE KEY | range FILE LOW HIGH | verify FILE";
fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn number<T: FromStr>(s: &str) -> io::Result<T> {
    s.parse()
        .map_err(|_| bad("expected an unsigned decimal integer"))
}

/// The input line cap keeps even malformed streams within a fixed buffer budget.
fn records(mut input: impl BufRead) -> impl Iterator<Item = io::Result<Record>> {
    use std::io::Read;
    let mut line = Vec::with_capacity(128);
    let mut line_no = 0u64;
    std::iter::from_fn(move || {
        line.clear();
        match input.by_ref().take(129).read_until(b'\n', &mut line) {
            Ok(0) => None,
            Err(e) => Some(Err(e)),
            Ok(_) => {
                line_no += 1;
                let parsed = (|| {
                    if line.len() > 128 {
                        return None;
                    }
                    let mut fields = std::str::from_utf8(&line).ok()?.split_ascii_whitespace();
                    let a = fields.next()?.parse().ok()?;
                    let b = fields.next()?.parse().ok()?;
                    fields.next().is_none().then_some((a, b))
                })();
                Some(
                    parsed.ok_or_else(|| bad(&format!("invalid key/value pair at line {line_no}"))),
                )
            }
        }
    })
}
fn run() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut output = io::BufWriter::new(io::stdout().lock());
    match args.as_slice() {
        [cmd, file, stride] if cmd == "build" => build_sorted(
            Path::new(file),
            number(stride)?,
            records(io::stdin().lock()),
        )?,
        [cmd, file, stride, limit] if cmd == "build" => build_unsorted(
            Path::new(file),
            number(stride)?,
            number(limit)?,
            records(io::stdin().lock()),
        )?,
        [cmd, file, key] if cmd == "get" => {
            match Index::open(Path::new(file))?.get(number(key)?)? {
                Some(v) => writeln!(output, "{v}")?,
                None => writeln!(output, "missing")?,
            }
        }
        [cmd, file, lo, hi] if cmd == "range" => {
            Index::open(Path::new(file))?.range(number(lo)?, number(hi)?, |(k, v)| {
                writeln!(output, "{k}\t{v}")
            })?
        }
        [cmd, file] if cmd == "verify" => {
            writeln!(output, "{} records", Index::open(Path::new(file))?.len())?
        }
        _ => return Err(bad(USAGE)),
    }
    output.flush()
}
fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        eprintln!("segment-index: {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
