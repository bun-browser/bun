"""Generates the Inno Setup wizard branding images for Bam.

Run from the repo root:  python scripts/installer/gen-images.py
Outputs scripts/installer/bam-wizard.png (404x772, 164:314) and
scripts/installer/bam-wizard-small.png (256x256, square).
"""
import math
import os

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PUBLIC = os.path.join(ROOT, "ui", "public")
OUT = os.path.dirname(os.path.abspath(__file__))

BG_TOP = (20, 22, 31)       # #14161f (Bam matte dark)
BG_BOTTOM = (30, 33, 49)    # #1e2131
ACCENT = (157, 184, 255)    # #9db8ff (Bam default accent)
MUTED = (148, 154, 178)     # #949ab2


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
    w, h = 404, 772
    bg = vertical_gradient(w, h, BG_TOP, BG_BOTTOM)
    bg = add_glow(bg, w // 2, 300, 300, ACCENT, 34)
    bg = add_glow(bg, w // 2, 640, 220, ACCENT, 14)

    icon = Image.open(os.path.join(PUBLIC, "bam-icon.png")).convert("RGBA")
    icon = icon.resize((220, 220), Image.LANCZOS)
    bg.alpha_composite(icon, ((w - 220) // 2, 205))

    logo = Image.open(os.path.join(PUBLIC, "bam-logo.png")).convert("RGBA")
    lw = 320
    lh = round(logo.height * lw / logo.width)
    logo = logo.resize((lw, lh), Image.LANCZOS)
    bg.alpha_composite(logo, ((w - lw) // 2, 452))

    draw = ImageDraw.Draw(bg)
    font = None
    for candidate in (
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ):
        if os.path.isfile(candidate):
            font = ImageFont.truetype(candidate, 20)
            break
    if font is None:
        font = ImageFont.load_default()
    tag = "a quiet browser"
    bbox = draw.textbbox((0, 0), tag, font=font)
    tw = bbox[2] - bbox[0]
    draw.text(((w - tw) // 2, 590), tag, font=font, fill=MUTED + (255,))

    # Subtle accent rule near the bottom.
    draw.rounded_rectangle((w // 2 - 28, 720, w // 2 + 28, 724), radius=2, fill=ACCENT + (160,))

    out = bg.convert("RGBA")
    out.save(os.path.join(OUT, "bam-wizard.png"))

    # The bunny glyph is visually left-heavy (big round head on the left, ears
    # upper-right), so in the top-right corner slot it reads as shifted left.
    # Scale it slightly and nudge it right inside the transparent canvas.
    source = Image.open(os.path.join(PUBLIC, "bam-icon-256.png")).convert("RGBA")
    size = round(256 * 0.86)
    scaled = source.resize((size, size), Image.LANCZOS)
    sx0, sy0, sx1, sy1 = scaled.getchannel("A").getbbox()
    glyph_w, glyph_h = sx1 - sx0, sy1 - sy0
    right_margin = 12
    gx = 256 - right_margin - glyph_w
    gy = (256 - glyph_h) // 2
    small = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
    small.alpha_composite(scaled, (gx - sx0, gy - sy0))
    small.save(os.path.join(OUT, "bam-wizard-small.png"))

    print("generated:", os.path.join(OUT, "bam-wizard.png"))
    print("generated:", os.path.join(OUT, "bam-wizard-small.png"))


if __name__ == "__main__":
    main()
