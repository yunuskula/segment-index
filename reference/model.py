"""Small in-memory format oracle, implemented solely with the Python standard library."""
import struct
import zlib


def tag(data):
    return struct.pack("<I", zlib.crc32(data))


def encode(rows, capacity):
    """Materialize and sort a finite iterable; produce the canonical v1 image."""
    rows = sorted(rows)
    if not 1 <= capacity <= 65536:
        raise ValueError("capacity")
    if any(a[0] == b[0] for a, b in zip(rows, rows[1:])):
        raise ValueError("duplicate key")
    header = struct.pack("<8sIIQI", b"SGIDX001", capacity, 0, len(rows), 0)
    data, fences = bytearray(), bytearray()
    for start in range(0, len(rows), capacity):
        ordinal = struct.pack("<Q", start // capacity)
        block = b"".join(struct.pack("<QQ", *row) for row in rows[start:start + capacity])
        data.extend(block + tag(ordinal + block))
        fences.extend(block[:8] + tag(ordinal + block[:8]))
    return header + tag(header) + data + fences


class Model:
    def __init__(self, rows):
        self.values = {}
        for key, value in rows:
            if key in self.values:
                raise ValueError("duplicate key")
            self.values[key] = value

    def get(self, key):
        return self.values.get(key)

    def inclusive(self, low, high):
        return sorted((k, v) for k, v in self.values.items() if low <= k <= high)
