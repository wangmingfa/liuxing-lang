#!/usr/bin/env python3
"""生成 Liuxing 的标志与编辑器图标。

标志 = 一条带渐变的涡旋尾迹（椭圆环，宽度沿参数先胀后收，出尾处向外甩）
      + 一颗四角星芒压在环上（流星的"核"）+ 两颗小星点。

一条命令重出全部文件（在仓库根执行）：

    python3 assets/gen_logo.py

产出：
    assets/logo.svg                          主标志，256×256，透明底
    assets/logo-badge.svg                    深色圆角底板版
    extensions/vscode-lx/icons/lx-dark.svg   16–24 px 文件图标（深色主题）
    extensions/vscode-lx/icons/lx-light.svg  同上（浅色主题）
    extensions/zed-lx/icons/lx-*.svg         Zed 图标主题用（与上面同几何）

改形状就改 PARAMS，别手改 SVG——坐标是算出来的。
"""

import math
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# 主标志的几何参数（256×256 画布）
PARAMS = dict(
    cx=122, cy=138,           # 椭圆中心
    rx=86, ry=52,             # 椭圆半径
    ang=-18,                  # 旋转角（度，顺时针为正）
    t0=-186, t1=146,          # 起止参数角（度）
    wmax=33,                  # 尾迹最宽处
    grow=0.62,                # 出尾时的外扩系数
    taper_in=0.35,            # 头部收细力度
    n=180,                    # 采样点数
)

STARS = [  # cx, cy, 长半径, 短半径
    (168, 96, 46, 9.5),
    (208, 50, 12, 3.0),
    (64, 66, 8, 2.2),
]

RING_STOPS = [  # offset, color
    (0.0, "#7C5CFF"),
    (0.45, "#4C6FFF"),
    (1.0, "#22D3EE"),
]
STAR_STOPS = [(0.0, "#22D3EE"), (0.5, "#5B7CFF"), (1.0, "#A78BFA")]


def ribbon(**p):
    """沿椭圆算一条宽度渐变的带状尾迹，返回 polygon 的 points。"""
    a = math.radians(p["ang"])
    ca, sa = math.cos(a), math.sin(a)
    left, right = [], []
    n = p["n"]
    for i in range(n + 1):
        s = i / n
        t = math.radians(p["t0"] + (p["t1"] - p["t0"]) * s)
        rr = 1 + p["grow"] * s * s
        ex, ey = p["rx"] * rr * math.cos(t), p["ry"] * rr * math.sin(t)
        x = p["cx"] + ex * ca - ey * sa
        y = p["cy"] + ex * sa + ey * ca
        dx, dy = -p["rx"] * math.sin(t), p["ry"] * math.cos(t)
        ln = math.hypot(dx, dy) or 1
        px, py = -dy / ln, dx / ln
        w = p["wmax"] * (math.sin(math.pi * min(1, s * 1.06)) ** 0.75)
        w *= 1 - p["taper_in"] * (1 - s) ** 3
        left.append((x + px * w / 2, y + py * w / 2))
        right.append((x - px * w / 2, y - py * w / 2))
    pts = left + right[::-1]
    return " ".join(f"{x:.1f},{y:.1f}" for x, y in pts)


def sparkle(cx, cy, big, small):
    pts = []
    for k in range(4):
        ang = math.radians(90 * k)
        pts.append((cx + big * math.cos(ang), cy + big * math.sin(ang)))
        ang2 = math.radians(90 * k + 45)
        pts.append((cx + small * math.cos(ang2), cy + small * math.sin(ang2)))
    return "M " + " L ".join(f"{x:.1f} {y:.1f}" for x, y in pts) + " Z"


def stops(stops_):
    return "".join(
        f'\n      <stop offset="{o}" stop-color="{c}"/>' for o, c in stops_
    )


def defs(ring_stops, star_stops, prefix=""):
    return (
        "  <defs>\n"
        f'    <linearGradient id="{prefix}ring" x1="0" y1="0" x2="1" y2="1">'
        f"{stops(ring_stops)}\n    </linearGradient>\n"
        f'    <linearGradient id="{prefix}star" x1="0" y1="1" x2="1" y2="0">'
        f"{stops(star_stops)}\n    </linearGradient>\n"
        "  </defs>\n"
    )


def mark(scale=1.0, dx=0.0, dy=0.0, prefix=""):
    """标志主体；scale/dx/dy 用于塞进底板时缩放平移。"""
    g = ""
    if scale != 1.0 or dx or dy:
        g = f'  <g transform="translate({dx} {dy}) scale({scale})">\n'
    body = (
        f'  <polygon points="{ribbon(**PARAMS)}" fill="url(#{prefix}ring)"/>\n'
        + "".join(
            f'  <path d="{sparkle(*s)}" fill="url(#{prefix}star)"/>\n' for s in STARS
        )
    )
    if g:
        return g + body + "  </g>\n"
    return body


def write(rel, text):
    path = os.path.join(ROOT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    print("written", rel)


def main():
    head = (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" '
        'width="256" height="256" role="img" aria-label="Liuxing (lx)">\n'
    )
    write(
        "assets/logo.svg",
        head
        + "  <title>Liuxing (lx)</title>\n"
        + "  <desc>涡旋尾迹上的一颗星芒：流星的轨迹与闪光。</desc>\n"
        + defs(RING_STOPS, STAR_STOPS)
        + mark()
        + "</svg>\n",
    )

    write(
        "assets/logo-badge.svg",
        head
        + "  <title>Liuxing (lx)</title>\n"
        + defs(RING_STOPS, STAR_STOPS)
        + '  <rect x="0" y="0" width="256" height="256" rx="60" fill="#12142B"/>\n'
        + mark(scale=0.86, dx=18, dy=18)
        + "</svg>\n",
    )

    # 16–24 px 用的简化版：环更粗、星更大、去掉小星点，纯色两段渐变
    icon = dict(PARAMS)
    icon.update(cx=10.4, cy=13.2, rx=7.6, ry=4.6, wmax=4.3, grow=0.42, t0=-172, t1=150, n=120)
    icon_stars = [(15.2, 8.8, 5.0, 1.35)]
    icon_head = (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" '
        'width="24" height="24">\n'
    )
    for theme, ring, star in (
        (
            "dark",
            [(0.0, "#8B7BFF"), (1.0, "#22D3EE")],
            [(0.0, "#EAF6FF"), (1.0, "#EDE9FE")],
        ),
        (
            "light",
            [(0.0, "#4F46E5"), (1.0, "#0891B2")],
            [(0.0, "#5B21B6"), (1.0, "#0E7490")],
        ),
    ):
        body = (
            f'  <polygon points="{ribbon(**icon)}" fill="url(#ring)"/>\n'
            + "".join(
                f'  <path d="{sparkle(*s)}" fill="url(#star)"/>\n' for s in icon_stars
            )
        )
        svg = icon_head + defs(ring, star) + body + "</svg>\n"
        for ext in ("vscode-lx", "zed-lx"):
            write(f"extensions/{ext}/icons/lx-{theme}.svg", svg)


if __name__ == "__main__":
    main()
