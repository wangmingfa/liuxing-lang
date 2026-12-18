#!/usr/bin/env python3
"""比较 lxui 与 cpui-render 渲染出的两帧 PNG 是否达到 ±1px 边界容差。

口径：
- 尺寸必须一致；
- 参考帧里 3x3 邻域纯色（非边界）的像素，必须逐字节相同（抓几何/颜色错位）；
- 边界像素允许抗锯齿覆盖差异：整帧差异像素占比 <= 2%，最大通道差 <= 32。
"""
import struct
import sys
import zlib

MAX_MISMATCH_RATIO = 0.02
MAX_CHANNEL_DELTA = 32


def load_png(path):
    data = open(path, "rb").read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path}: 不是 PNG")
    pos = 8
    idat = bytearray()
    width = height = bit_depth = color_type = None
    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        tag = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        if tag == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack(">IIBB", body[:10])
        elif tag == b"IDAT":
            idat.extend(body)
        pos += 12 + length
    if bit_depth != 8 or color_type not in (2, 6):
        raise SystemExit(f"{path}: 仅支持 8 位 RGB/RGBA PNG")
    channels = 3 if color_type == 2 else 4
    raw = zlib.decompress(bytes(idat))
    stride = width * channels
    out = bytearray(width * height * 4)
    prev = bytearray(stride)
    pos = 0
    for y in range(height):
        filt = raw[pos]
        line = bytearray(raw[pos + 1 : pos + 1 + stride])
        pos += 1 + stride
        if filt:
            for x in range(stride):
                a = line[x - channels] if x >= channels else 0
                b = prev[x]
                c = prev[x - channels] if x >= channels else 0
                if filt == 1:
                    pred = a
                elif filt == 2:
                    pred = b
                elif filt == 3:
                    pred = (a + b) >> 1
                elif filt == 4:
                    pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                    pred = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                else:
                    raise SystemExit(f"{path}: 未知 PNG filter {filt}")
                line[x] = (line[x] + pred) & 0xFF
        row = bytearray()
        if channels == 4:
            row = line
        else:
            for x in range(width):
                row.extend(line[x * 3 : x * 3 + 3])
                row.append(255)
        out[y * width * 4 : (y + 1) * width * 4] = row
        prev = line
    return width, height, out


def flat_reference(pixels, width, height):
    """参考帧中 3x3 邻域纯色的像素（非抗锯齿边界）。"""
    out = bytearray(width * height)
    for y in range(height):
        for x in range(width):
            i = (y * width + x) * 4
            p = pixels[i : i + 4]
            flat = True
            for dy in (-1, 0, 1):
                yy = y + dy
                if yy < 0 or yy >= height:
                    continue
                for dx in (-1, 0, 1):
                    xx = x + dx
                    if xx < 0 or xx >= width:
                        continue
                    j = (yy * width + xx) * 4
                    if pixels[j : j + 4] != p:
                        flat = False
                        break
                if not flat:
                    break
            out[y * width + x] = 1 if flat else 0
    return out


def main():
    if len(sys.argv) != 3:
        raise SystemExit("用法: check.py <lxui.png> <cpui_ref.png>")
    w1, h1, a = load_png(sys.argv[1])
    w2, h2, b = load_png(sys.argv[2])
    if (w1, h1) != (w2, h2):
        raise SystemExit(f"尺寸不一致: lxui={w1}x{h1} cpui={w2}x{h2}")
    flat = flat_reference(b, w1, h1)
    mismatches = 0
    interior_bad = 0
    max_delta = 0
    diff_sum = 0
    min_x = w1
    min_y = h1
    max_x = max_y = -1
    for idx in range(w1 * h1):
        i = idx * 4
        deltas = [abs(a[i + k] - b[i + k]) for k in range(4)]
        delta = max(deltas)
        if delta == 0:
            continue
        mismatches += 1
        diff_sum += sum(deltas)
        max_delta = max(max_delta, delta)
        x, y = idx % w1, idx // w1
        min_x, min_y = min(min_x, x), min(min_y, y)
        max_x, max_y = max(max_x, x), max(max_y, y)
        if flat[idx]:
            interior_bad += 1
    total = w1 * h1
    ratio = mismatches / total
    print(
        f"parity: pixels={total} mismatch={mismatches} ({ratio * 100:.2f}%) "
        f"max_delta={max_delta} mean_abs={diff_sum / (total * 4):.4f} "
        f"interior_mismatch={interior_bad}"
    )
    if mismatches:
        print(
            f"parity: mismatch_bbox=({min_x},{min_y})-({max_x},{max_y}) "
            f"(w={max_x - min_x + 1}, h={max_y - min_y + 1})"
        )
    if interior_bad:
        raise SystemExit(f"失败: {interior_bad} 个非边界像素不一致（超出 ±1px 容差）")
    if ratio > MAX_MISMATCH_RATIO:
        raise SystemExit(f"失败: 差异像素占比 {ratio * 100:.2f}% > {MAX_MISMATCH_RATIO * 100:.0f}%")
    if max_delta > MAX_CHANNEL_DELTA:
        raise SystemExit(f"失败: 最大通道差 {max_delta} > {MAX_CHANNEL_DELTA}")
    print("parity: PASS")


if __name__ == "__main__":
    main()
