"""从 assets/logo-source.png 派生仓库里所有 logo 资产。

用法（在仓库根）：python3 assets/gen_logo.py
依赖：pillow（python3 -m pip install pillow）

原图是黑底霓虹星轨，这里做三件事：
1. 把黑底抠成透明：按亮度当 alpha，再反预乘把颜色还原出来（否则边缘发黑）。
2. 主标志 / 深色底板 / 编辑器文件图标各出一份。
3. 编辑器图标用「星芒核心」那块方形裁切——整幅太宽，16 px 下只剩一条糊影。

改图只改下面的参数，别手改生成出来的 PNG。
"""

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "assets" / "logo-source.png"

# 噪声地板：原图黑底有细微抖动，低于这个亮度一律当背景
NOISE_FLOOR = 12
# 反预乘的上限倍数：暗部小 alpha 放大太多会起白雾
UNPREMUL_CAP = 4.0

# 编辑器图标的方形裁切（原图坐标）：星芒 + 部分星轨，16 px 下仍能认出是颗星
ICON_CROP = (430, 170, 950, 720)

# 浅色主题的图标：原图的亮青在浅底上几乎看不见，换成深紫→深青的双色
LIGHT_RAMP = ((43, 27, 132), (14, 116, 144))  # #2B1B84 → #0E7490

BADGE_BG = (13, 15, 26)
BADGE_RADIUS = 88


def load_keyed() -> Image.Image:
    """读原图并把黑底换成 alpha。"""
    src = Image.open(SRC).convert("RGB")
    px = src.load()
    out = Image.new("RGBA", src.size)
    o = out.load()
    w, h = src.size
    for y in range(h):
        for x in range(w):
            r, g, b = px[x, y]
            m = max(r, g, b)
            if m <= NOISE_FLOOR:
                o[x, y] = (0, 0, 0, 0)
                continue
            a = round((m - NOISE_FLOOR) * 255 / (255 - NOISE_FLOOR))
            # 反预乘：颜色除以 alpha，倍数封顶，避免暗部噪声被放大成雾
            k = min(255 / m, UNPREMUL_CAP)
            o[x, y] = (
                min(255, round(r * k)),
                min(255, round(g * k)),
                min(255, round(b * k)),
                a,
            )
    return out


def trim(img: Image.Image) -> Image.Image:
    mask = img.getchannel("A").point(lambda v: 255 if v >= 24 else 0)
    return img.crop(mask.getbbox())


def scaled(img: Image.Image, width: int) -> Image.Image:
    height = max(1, round(img.height * width / img.width))
    return img.resize((width, height), Image.LANCZOS)


def duotone(img: Image.Image) -> Image.Image:
    """把亮青渐变压成深紫→深青，供浅色主题使用。保留原 alpha。"""
    out = img.copy()
    px = out.load()
    for y in range(out.height):
        for x in range(out.width):
            r, g, b, a = px[x, y]
            if a == 0:
                continue
            t = (0.299 * r + 0.587 * g + 0.114 * b) / 255
            c0, c1 = LIGHT_RAMP
            px[x, y] = (
                round(c0[0] + (c1[0] - c0[0]) * t),
                round(c0[1] + (c1[1] - c0[1]) * t),
                round(c0[2] + (c1[2] - c0[2]) * t),
                a,
            )
    return out


def badge(mark: Image.Image, size: int = 512) -> Image.Image:
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ImageDraw.Draw(canvas).rounded_rectangle(
        (0, 0, size - 1, size - 1), radius=BADGE_RADIUS, fill=BADGE_BG + (255,)
    )
    inner = scaled(mark, round(size * 0.82))
    canvas.alpha_composite(
        inner, ((size - inner.width) // 2, (size - inner.height) // 2)
    )
    return canvas


def save(img: Image.Image, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path, optimize=True)
    size_kb = path.stat().st_size // 1024
    print(f"{path.relative_to(ROOT)}  {img.width}x{img.height}  {size_kb} KB")


def main() -> None:
    keyed = load_keyed()
    mark = trim(keyed)
    save(scaled(mark, 1400), ROOT / "assets" / "logo.png")
    save(badge(mark), ROOT / "assets" / "logo-badge.png")

    # 注意：ICON_CROP 用的是原图坐标，要从没裁剪过的图上切
    icon = keyed.crop(ICON_CROP)
    for ext in ("zed-lx", "vscode-lx"):
        icons = ROOT / "extensions" / ext / "icons"
        save(scaled(icon, 128), icons / "lx-dark.png")  # 深色主题：保留原色
        save(duotone(scaled(icon, 128)), icons / "lx-light.png")  # 浅色主题：深紫→深青


if __name__ == "__main__":
    main()
