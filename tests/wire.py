"""Cross-language golden bytes, forged metadata and real CLI entry points."""
import random
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "reference"))
from model import Model, encode, tag

binary = Path(sys.argv[1]).resolve()


def cli(*args, data=b"", success=True):
    result = subprocess.run([binary, *map(str, args)], input=data, capture_output=True)
    assert (result.returncode == 0) == success, (args, result.stderr)
    return result.stdout.decode().splitlines()


with tempfile.TemporaryDirectory() as scratch:
    path = Path(scratch) / "image"
    for seed in range(12):
        rng = random.Random(seed)
        keys = rng.sample(range(10000), seed * 7) + [2**64 - 1]
        rows = [(k, rng.getrandbits(64)) for k in keys]
        capacity = 1 + seed
        expected = encode(rows, capacity)
        text = "".join(f"{k} {v}\n" for k, v in rows).encode()
        cli("build", path, capacity, 3, data=text)
        assert path.read_bytes() == expected
        path.write_bytes(expected)
        model = Model(rows)
        for k in [0, keys[0], 2**64 - 1]:
            v = model.get(k)
            assert cli("get", path, k) == [str(v) if v is not None else "missing"]
        assert cli("range", path, 100, 9999) == [
            f"{k}\t{v}" for k, v in model.inclusive(100, 9999)
        ]
    for bad in [b"1\n", b"1 2 3\n", b"-1 3\n", b"x" * 4096, b"1 2\n0 3\n"]:
        cli("build", path, 1, data=bad, success=False)
        assert path.read_bytes() == expected
    original = encode([(1, 10), (4, 40), (7, 70)], 2)
    for offset, value in [(8, 0), (8, 65537), (12, 1), (24, 1), (16, 2**64 - 1)]:
        blob = bytearray(original)
        struct.pack_into("<Q" if offset == 16 else "<I", blob, offset, value)
        blob[28:32] = tag(blob[:28])
        path.write_bytes(blob)
        cli("verify", path, success=False)
    # Valid checksums, inconsistent fence or nonmonotone data.
    for offset in [48, 88]:
        blob = bytearray(original)
        struct.pack_into("<Q", blob, offset, 0)
        if offset == 48:
            blob[64:68] = tag(bytes(8) + blob[32:64])
        else:
            blob[96:100] = tag(bytes(8) + blob[88:96])
        path.write_bytes(blob)
        cli("verify", path, success=False)
print("Python oracle and malformed CLI fixtures passed")
