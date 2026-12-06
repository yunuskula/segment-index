"""Compile one semantic mutant at a time and require its named test to fail."""
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MUTANTS = [
    ("src/reader.rs", "self.fence(mid)? <= key", "self.fence(mid)? < key",
     "fence_and_endpoint_witnesses"),
    ("src/reader.rs", "if row.0 > high", "if row.0 >= high",
     "fence_and_endpoint_witnesses"),
    ("src/build.rs", "|prev| prev >= key", "|prev| prev > key",
     "malformed_build_preserves_committed_bytes"),
]


def exercise(root, test, env):
    return subprocess.run(["cargo", "test", "--locked", "--test", "engine", test, "--",
                           "--exact"], cwd=root, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True)


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    for path in ["src", "tests"]:
        shutil.copytree(ROOT / path, root / path)
    for path in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]:
        shutil.copy2(ROOT / path, root / path)
    env = dict(os.environ, CARGO_TARGET_DIR=str(root / "target"), CARGO_INCREMENTAL="0")
    for test in sorted({m[3] for m in MUTANTS}):
        result = exercise(root, test, env)
        assert result.returncode == 0 and f"test {test} ... ok" in result.stdout, result.stdout
    for relative, old, new, test in MUTANTS:
        path = root / relative
        source = path.read_text(encoding="utf8")
        assert source.count(old) == 1, f"stale mutation anchor: {old}"
        path.write_text(source.replace(old, new), encoding="utf8")
        result = exercise(root, test, env)
        assert result.returncode != 0 and f"test {test} ... FAILED" in result.stdout, result.stdout
        print(f"KILLED  {old}  =>  {new}  [{test}]", flush=True)
        path.write_text(source, encoding="utf8")
