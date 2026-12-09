import os
import struct
import zlib
from pathlib import Path

ROOT = Path(r"D:\projects random\multi rar")
OUT_TAURI = ROOT / "src-tauri" / "icons"
OUT_INST = ROOT / "installer" / "Assets"
OUT_TAURI.mkdir(parents=True, exist_ok=True)
OUT_INST.mkdir(parents=True, exist_ok=True)


def render_mark_rgba(size: int) -> bytes:
    """Renders the Multi Rar interlocking prism M-vault emblem cleanly at `size x size` RGBA."""
    buf = bytearray(size * size * 4)

    def blend_pixel(x: int, y: int, r: int, g: int, b: int, a: float):
        if x < 0 or y < 0 or x >= size or y >= size or a <= 0.0:
            return
        idx = (y * size + x) * 4
        oa = buf[idx + 3] / 255.0
        na = a + oa * (1.0 - a)
        if na <= 1e-6:
            return
        buf[idx] = int(min(255, (r * a + buf[idx] * oa * (1.0 - a)) / na))
        buf[idx + 1] = int(min(255, (g * a + buf[idx + 1] * oa * (1.0 - a)) / na))
        buf[idx + 2] = int(min(255, (b * a + buf[idx + 2] * oa * (1.0 - a)) / na))
        buf[idx + 3] = int(min(255, na * 255.0))

    # Normalized coordinates [0, 256)
    s = 256.0 / size

    def point_in_poly(px: float, py: float, poly):
        inside = False
        n = len(poly)
        j = n - 1
        for i in range(n):
            xi, yi = poly[i]
            xj, yj = poly[j]
            if ((yi > py) != (yj > py)) and (px < (xj - xi) * (py - yi) / ((yj - yi) + 1e-12) + xi):
                inside = not inside
            j = i
        return inside

    left_pillar = [(56, 188), (56, 72), (92, 52), (92, 188)]
    right_pillar = [(164, 52), (200, 72), (200, 188), (164, 188)]
    center_bridge = [(92, 52), (128, 112), (164, 52), (164, 104), (128, 164), (92, 104)]
    amber_seal = [(108, 176), (148, 176), (128, 202)]

    # 2x2 supersampling for crisp anti-aliased edges
    subs = [0.25, 0.75]
    for y in range(size):
        for x in range(size):
            r_acc = g_acc = b_acc = a_acc = 0.0
            for sy in subs:
                for sx in subs:
                    px = (x + sx) * s
                    py = (y + sy) * s
                    # Rounded square background (16..240, rx=48)
                    dx = max(0.0, abs(px - 128.0) - (112.0 - 48.0))
                    dy = max(0.0, abs(py - 128.0) - (112.0 - 48.0))
                    in_bg = (dx * dx + dy * dy) <= (48.0 * 48.0)
                    if not in_bg:
                        continue
                    r, g, b = 15, 23, 42
                    # Subtle slate border ring
                    if (dx * dx + dy * dy) >= (45.0 * 45.0) and (abs(px - 128.0) > 64.0 or abs(py - 128.0) > 64.0):
                        r, g, b = 51, 65, 85
                    t = (px + py) / 512.0
                    if point_in_poly(px, py, left_pillar) or point_in_poly(px, py, right_pillar):
                        r = int(30 * (1 - t) + 13 * t)
                        g = int(90 * (1 - t) + 54 * t)
                        b = int(232 * (1 - t) + 158 * t)
                    elif point_in_poly(px, py, center_bridge):
                        ty = (py - 52.0) / 112.0
                        r = int(14 * (1 - ty) + 15 * ty)
                        g = int(165 * (1 - ty) + 118 * ty)
                        b = int(164 * (1 - ty) + 110 * ty)
                    elif point_in_poly(px, py, amber_seal):
                        r, g, b = 245, 158, 11
                    elif 70 <= px <= 186 and 198 <= py <= 206:
                        r, g, b = 56, 189, 248
                    r_acc += r
                    g_acc += g
                    b_acc += b
                    a_acc += 1.0
            if a_acc > 0:
                blend_pixel(x, y, int(r_acc / a_acc), int(g_acc / a_acc), int(b_acc / a_acc), a_acc / 4.0)
    return bytes(buf)


def encode_png(size: int, rgba: bytes) -> bytes:
    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    rows = bytearray()
    stride = size * 4
    for y in range(size):
        rows.append(0)
        rows.extend(rgba[y * stride : (y + 1) * stride])
    idat = zlib.compress(bytes(rows), 9)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


def encode_ico(images: list[tuple[int, bytes]]) -> bytes:
    header = struct.pack("<HHH", 0, 1, len(images))
    entries = bytearray()
    offset = 6 + 16 * len(images)
    payloads = bytearray()
    for size, png_bytes in images:
        w = 0 if size >= 256 else size
        h = 0 if size >= 256 else size
        entries.extend(struct.pack("<BBBBHHII", w, h, 0, 0, 1, 32, len(png_bytes), offset))
        payloads.extend(png_bytes)
        offset += len(png_bytes)
    return header + bytes(entries) + bytes(payloads)


def main():
    rendered = {s: encode_png(s, render_mark_rgba(s)) for s in (16, 32, 48, 50, 128, 256)}
    (OUT_TAURI / "32x32.png").write_bytes(rendered[32])
    (OUT_TAURI / "128x128.png").write_bytes(rendered[128])
    (OUT_TAURI / "128x128@2x.png").write_bytes(rendered[256])
    (OUT_TAURI / "icon.png").write_bytes(rendered[256])
    ico = encode_ico([(16, rendered[16]), (32, rendered[32]), (48, rendered[48]), (256, rendered[256])])
    (OUT_TAURI / "icon.ico").write_bytes(ico)
    (OUT_INST / "StoreLogo.png").write_bytes(rendered[50])
    (OUT_INST / "Square150x150Logo.png").write_bytes(rendered[128])
    (OUT_INST / "Square44x44Logo.png").write_bytes(rendered[48])
    print("Generated Multi Rar PNG & multi-res ICO assets successfully.")


if __name__ == "__main__":
    main()
