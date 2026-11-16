"""Packs PNG renders into a multi-resolution .ico (PNG-compressed entries, Vista+)."""
import struct, sys, os
def make_ico(png_dir, out, sizes=(16, 20, 24, 32, 40, 48, 64, 256)):
    entries = [(s, open(os.path.join(png_dir, f"{s}.png"), "rb").read()) for s in sizes]
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    dirs, blobs = b"", b""
    for s, data in entries:
        dirs += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), offset + len(blobs))
        blobs += data
    open(out, "wb").write(header + dirs + blobs)
if __name__ == "__main__":
    make_ico(sys.argv[1], sys.argv[2])
