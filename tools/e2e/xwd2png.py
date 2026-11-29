"""Turns the output of `xwd` (32 bits per pixel, TrueColor: what Xvfb gives) into a PNG, with the standard library only.

  xwd -root -display :99 | python3 xwd2png.py out.png [x y width height]
"""
import struct
import sys
import zlib


def main():
    data = sys.stdin.buffer.read()
    (header_size,) = struct.unpack('>I', data[:4])
    f = struct.unpack('>25I', data[:100])
    width, height, bpp, bytes_per_line, ncolors = f[4], f[5], f[11], f[12], f[19]
    byte_order = f[7]  # 0: least significant byte first
    red_mask, green_mask, blue_mask = f[14], f[15], f[16]
    step = bytes_per_line // width  # 4: the server stores 24-bit colour in 32-bit pixels
    assert step in (3, 4), 'only 24 and 32 bits per pixel'
    start = header_size + ncolors * 12
    rows = []
    shifts = [(m & -m).bit_length() - 1 for m in (red_mask, green_mask, blue_mask)]
    box = list(map(int, sys.argv[2:6])) if len(sys.argv) >= 6 else [0, 0, width, height]
    x0, y0, w, h = box
    for y in range(y0, y0 + h):
        line = data[start + y * bytes_per_line: start + y * bytes_per_line + width * step]
        row = bytearray([0])
        for x in range(x0, x0 + w):
            p = int.from_bytes(line[x * step:(x + 1) * step], 'little' if byte_order == 0 else 'big')
            row += bytes(((p >> shifts[0]) & 255, (p >> shifts[1]) & 255, (p >> shifts[2]) & 255))
        rows.append(bytes(row))
    raw = b''.join(rows)

    def chunk(kind, body):
        c = struct.pack('>I', len(body)) + kind + body
        return c + struct.pack('>I', zlib.crc32(kind + body) & 0xffffffff)

    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw, 6)) + chunk(b'IEND', b'')
    with open(sys.argv[1], 'wb') as out:
        out.write(png)


main()
