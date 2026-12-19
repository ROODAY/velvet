# /// script
# requires-python = "==3.13.*"
# dependencies = ["pillow==13.0.0"]
# ///
"""Render every app icon from the Velvet mark geometry (see docs/brand/README.md).

Run from the repo root:  uv run tool/icons/render_icons.py
Needs uv, which installs the pinned Python and Pillow. Draws at 4x and downsamples with LANCZOS. Idempotent.
"""
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[2]
BG = (0x1E, 0x15, 0x33)
ACCENT = (0xA7, 0x8B, 0xFA)
WHITE = (255, 255, 255)
ROW_ALPHA = 0.55
SS = 4  # supersampling factor

# Mark geometry, in mark units (36x36 box): (row y, line end x). Circle r=3 at x=8.
ROWS = [(9, 31), (18, 27), (27, 23)]
CIRCLE_X, R, STROKE, LINE_X0 = 8, 3, 3, 15


def mark_layer(size, unit, ox, oy):
    """RGBA mark in light colours on transparent, drawn at SS x then downsampled."""
    big = size * SS
    out = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    for i, (y, x1) in enumerate(ROWS):
        color, opacity = (ACCENT, 1.0) if i == 0 else (WHITE, ROW_ALPHA)
        mask = Image.new("L", (big, big), 0)
        d = ImageDraw.Draw(mask)
        k = unit * SS

        def pt(ux, uy):
            return (ox + ux * unit) * SS, (oy + uy * unit) * SS

        cx, cy = pt(CIRCLE_X, y)
        d.ellipse([cx - R * k, cy - R * k, cx + R * k, cy + R * k], fill=255)
        ax, ay = pt(LINE_X0, y)
        bx, by = pt(x1, y)
        w = STROKE * k
        d.rectangle([ax, ay - w / 2, bx, by + w / 2], fill=255)  # round caps below
        for ex, ey in ((ax, ay), (bx, by)):
            d.ellipse([ex - w / 2, ey - w / 2, ex + w / 2, ey + w / 2], fill=255)
        mask = mask.point(lambda v, o=opacity: round(v * o))
        layer = Image.new("RGBA", (big, big), color + (0,))
        layer.putalpha(mask)
        out = Image.alpha_composite(out, layer)
    return out.resize((size, size), Image.LANCZOS)


def tile(size, rounded):
    """The app icon: dark tile with the mark. Rounded = RGBA, square = opaque RGB."""
    big = size * SS
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    if rounded:
        d.rounded_rectangle([0, 0, big - 1, big - 1], radius=230 / 1024 * big, fill=BG + (255,))
    else:
        d.rectangle([0, 0, big, big], fill=BG + (255,))
    img = img.resize((size, size), Image.LANCZOS)
    # The 1024 SVG: translate(205 205) scale(17.06)
    img = Image.alpha_composite(img, mark_layer(size, 17.06 / 1024 * size, 205 / 1024 * size, 205 / 1024 * size))
    return img if rounded else img.convert("RGB")


def foreground(px):
    """Adaptive-icon foreground: 108 dp canvas, the 36-unit mark box in the 66 dp safe zone."""
    unit = 66 / 36 * px / 108
    off = (px - 36 * unit) / 2
    return mark_layer(px, unit, off, off)


def save_png(img, rel):
    p = ROOT / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    img.save(p, "PNG", optimize=True)  # Pillow writes pixel data only, no metadata chunks


def save_webp(img, rel):
    p = ROOT / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    img.save(p, "WEBP", lossless=True, quality=100, method=6)


def main():
    # Android
    res = "apps/mobile/android/app/src/main/res/"
    for name, d in [("mdpi", 1), ("hdpi", 1.5), ("xhdpi", 2), ("xxhdpi", 3), ("xxxhdpi", 4)]:
        save_webp(tile(round(48 * d), True), f"{res}mipmap-{name}/ic_launcher.webp")
        save_webp(foreground(round(108 * d)), f"{res}mipmap-{name}/ic_launcher_foreground.webp")
    (ROOT / res / "values/ic_launcher_background.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n<resources>\n'
        '    <color name="ic_launcher_background">#1E1533</color>\n</resources>\n',
        encoding="utf-8", newline="\n")

    # Web
    pub = "apps/web/public/"
    save_png(tile(192, True), pub + "icon-192.png")
    save_png(tile(512, True), pub + "icon-512.png")
    save_png(tile(180, False), pub + "apple-touch-icon.png")
    tile(256, True).save(ROOT / pub / "favicon.ico", format="ICO", sizes=[(16, 16), (32, 32), (48, 48)])

    # iOS: every existing PNG, opaque, from the square icon
    ios = ROOT / "apps/mobile/ios/Runner/Assets.xcassets/AppIcon.appiconset"
    for f in sorted(ios.glob("Icon-App-*.png")):
        base, _, scale = f.stem[len("Icon-App-"):].partition("@")
        side = float(base.split("x")[0]) * int(scale.rstrip("x"))
        save_png(tile(round(side), False), f"apps/mobile/ios/Runner/Assets.xcassets/AppIcon.appiconset/{f.name}")


if __name__ == "__main__":
    main()
