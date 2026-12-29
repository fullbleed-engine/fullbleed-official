"""Rebuild field/levels.png from synthetic meter samples with the standard library."""

from math import exp, sin
from pathlib import Path
from struct import pack
from zlib import compress, crc32


def peak(frame):
    noise = 0.051 + 0.016 * sin(frame * 1.9) + 0.007 * sin(frame / 4)
    step = sum(0.04 * exp(-((frame - n) ** 2) / 2) for n in (92, 99, 106, 113))
    bell = 0.20 * exp(-(frame - 161) / 7) if frame >= 161 else 0
    return (noise + step + bell) / 0.32


def chunk(tag, data):
    return pack(">I", len(data)) + tag + data + pack(">I", crc32(tag + data))


def pixel(x, y):
    frame = x // 6
    if x % 6 < 4 and abs(y - 125) <= 120 * peak(frame):
        return "ff653a" if 161 <= frame < 175 else "513f99"
    if x % 210 < 2 or y in (65, 125, 185):
        return "dcd8eb"
    return "f4f2fb"


if __name__ == "__main__":
    scanlines = b"".join(
        b"\0" + bytes.fromhex("".join(pixel(x, y) for x in range(1260))) for y in range(250)
    )
    target = Path(__file__).parent / "field" / "levels.png"
    target.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", pack(">2I5B", 1260, 250, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", compress(scanlines, 9))
        + chunk(b"IEND", b"")
    )
