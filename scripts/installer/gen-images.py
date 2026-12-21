"""Generates the Inno Setup wizard branding images for Bun.

Run from the repo root:  python scripts/installer/gen-images.py
Outputs scripts/installer/bun-wizard.png (404x772, 164:314 — one large bunny
on the Bun backdrop) and scripts/installer/bun-wizard-small.png (256x256,
square — small header logo nudged right).
"""
import math
import os

from PIL import Image

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PUBLIC = os.path.join(ROOT, "ui", "public")
OUT = os.path.dirname(os.path.abspath(__file__))

BG_TOP = (20, 22, 31)       # #14161f (Bun matte dark)
BG_BOTTOM = (30, 33, 49)    # #1e2131
ACCENT = (157, 184, 255)    # #9db8ff (Bun default accent)


def vertical_gradient(w, h, top, bottom):
    img = Image.new("RGBA", (w, h), top + (255,))
    px = img.load()
    for y in range(h):
        t = y / max(1, h - 1)
        c = (
            int(top[0] + (bottom[0] - top[0]) * t),
            int(top[1] + (bottom[1] - top[1]) * t),
            int(top[2] + (bottom[2] - top[2]) * t),
        )
        for x in range(w):
            px[x, y] = c + (255,)
    return img


def add_glow(img, cx, cy, radius, color, peak_alpha):
    """Soft radial accent glow over a copy of the image."""
    w, h = img.size
    glow = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    px = glow.load()
    for y in range(h):
        for x in range(w):
            d = math.hypot(x - cx, y - cy)
            if d >= radius:
                continue
            t = 1.0 - d / radius
            a = int(peak_alpha * (t * t))
            if a > 0:
                px[x, y] = color + (a,)
    return Image.alpha_composite(img, glow)


def main():
    # Left panel: a single large bunny glyph on the dark Bun backdrop.
    w, h = 404, 772
    bg = vertical_gradient(w, h, BG_TOP, BG_BOTTOM)
    size = 360
    bg = add_glow(bg, w // 2, h // 2, size // 2 + 120, ACCENT, 34)

    icon = Image.open(os.path.join(PUBLIC, "bun-icon.png")).convert("RGBA")
    icon = icon.resize((size, size), Image.LANCZOS)
    bg.alpha_composite(icon, ((w - size) // 2, (h - size) // 2))

    out = bg.convert("RGBA")
    out.save(os.path.join(OUT, "bun-wizard.png"))

    # The bunny glyph is visually left-heavy (big round head on the left, ears
    # upper-right), so in the top-right corner slot it reads as shifted left.
    # Scale it slightly and nudge it right inside the transparent canvas.
    source = Image.open(os.path.join(PUBLIC, "bun-icon-256.png")).convert("RGBA")
    size = round(256 * 0.86)
    scaled = source.resize((size, size), Image.LANCZOS)
    sx0, sy0, sx1, sy1 = scaled.getchannel("A").getbbox()
    glyph_w, glyph_h = sx1 - sx0, sy1 - sy0
    right_margin = 12
    gx = 256 - right_margin - glyph_w
    gy = (256 - glyph_h) // 2
    small = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
    small.alpha_composite(scaled, (gx - sx0, gy - sy0))
    small.save(os.path.join(OUT, "bun-wizard-small.png"))

    print("generated:", os.path.join(OUT, "bun-wizard.png"))
    print("generated:", os.path.join(OUT, "bun-wizard-small.png"))


if __name__ == "__main__":
    main()
