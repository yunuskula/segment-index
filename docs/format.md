# Segment format v1

All integers are unsigned and little-endian. Offsets below are byte offsets from the start of the file. A snapshot contains a 32-byte header, packed blocks in ascending key order, then a dense array of sparse fence entries. The empty snapshot contains exactly the header. No alignment padding is permitted.

| Header offset | Width | Field |
| ---: | ---: | --- |
| 0 | 8 | ASCII magic and version `SGIDX001` |
| 8 | 4 | Block capacity B, from 1 to 65,536 records |
| 12 | 4 | Reserved, zero |
| 16 | 8 | Record count N |
| 24 | 4 | Reserved, zero |
| 28 | 4 | CRC-32 over header bytes 0 through 27 |

For M = ceil(N/B), block i starts at `32 + i*(16*B + 4)`. Its payload is `min(B, N-i*B)` pairs of (key, value), eight bytes per integer. A four-byte CRC immediately follows the payload. Its input is the eight-byte little-endian block ordinal followed by the payload. The last block uses its actual length.

The directory begins at `D = 32 + 16*N + 4*M`. Entry i at `D + 12*i` consists of the block's first key and a four-byte CRC over the eight-byte little-endian ordinal followed by the eight-byte key. The sole valid file length is `D + 12*M`. Calculations use widened arithmetic before narrowing to the file API's u64 offset. The stored ordinal binding detects relocation of otherwise intact pages between ordinals.

All tags use CRC-32/ISO-HDLC, reflected polynomial `0xEDB88320`, initial register and final XOR both `0xFFFFFFFF`. The check value for ASCII `123456789` is `0xCBF43926`. The format covers accidental corruption. A party able to rewrite a file can recompute its tags.

An opener validates the header and exact file length before allocating page storage. It checks every fence, page checksum, first-key match, and the strictly increasing order of every adjacent pair, including block boundaries. Missing paths retain the operating system error. Short reads propagate an I/O error. Invalid metadata and checksum failures return `InvalidData`. No recovery code attempts to guess missing bytes.

`reference/model.py` independently produces complete images using Python's struct and zlib. For example, the three keys 1, 4, 7 with B=2 place two data blocks at offsets 32 and 68, the directory at 88, and EOF at 112. The malformed-file suite uses this layout to alter an entry and recompute its CRC, exercising semantic validation separately from the checksum.
