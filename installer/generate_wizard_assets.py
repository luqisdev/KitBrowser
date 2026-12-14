"""Generate branded Graphite + soft lavender Inno Setup wizard bitmaps from KitBW's two-piece K monogram.

Outputs:
- installer/wizard_side.bmp (164x314, 24-bit BMP)
- installer/wizard_small.bmp (55x55, 24-bit BMP)
"""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

OUT = Path(__file__).resolve().parent
SCALE = 4

BG_TOP = (18, 19, 24)      # #121318
BG_BOT = (26, 28, 36)      # #1A1C24
CARD_BG = (35, 38, 49)     # #232631
BORDER = (52, 56, 72)
FG = (238, 240, 246)       # #EEF0F6
SEC = (165, 173, 191)      # #A5ADBF
ACCENT = (182, 169, 245)   # #B6A9F5


def load_font(px, bold=False):
    candidates = (
        [r"C:\Windows\Fonts\segoeuib.ttf", r"C:\Windows\Fonts\arialbd.ttf"]
        if bold
        else [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf"]
    )
    for fp in candidates:
        try:
            return ImageFont.truetype(fp, px)
        except OSError:
            pass
    return ImageFont.load_default()


def draw_k_monogram(d: ImageDraw.ImageDraw, ox: float, oy: float, sz: float):
    px = lambda v: ox + (v / 64.0) * sz
    py = lambda v: oy + (v / 64.0) * sz
    stem = [px(11), py(10), px(24), py(54)]
    d.rounded_rectangle(stem, radius=max(2, (px(24) - px(11)) * 0.5), fill=FG)
    pts = [
        (px(53), py(10)),
        (px(38), py(10)),
        (px(26), py(32)),
        (px(38), py(54)),
        (px(53), py(54)),
        (px(39), py(32)),
    ]
    d.polygon(pts, fill=ACCENT)


def make_side_bmp():
    w, h = 164, 314
    hi = Image.new("RGB", (w * SCALE, h * SCALE), BG_TOP)
    d = ImageDraw.Draw(hi)
    # Subtle vertical charcoal gradient
    for y in range(h * SCALE):
        t = y / float(h * SCALE - 1)
        r = int(BG_TOP[0] + (BG_BOT[0] - BG_TOP[0]) * t)
        g = int(BG_TOP[1] + (BG_BOT[1] - BG_TOP[1]) * t)
        b = int(BG_TOP[2] + (BG_BOT[2] - BG_TOP[2]) * t)
        d.line([(0, y), (w * SCALE, y)], fill=(r, g, b))

    # Subtle right-edge hairline
    d.line([(w * SCALE - SCALE, 0), (w * SCALE - SCALE, h * SCALE)], fill=BORDER, width=SCALE)

    # Soft lavender glow-free badge holding monogram
    badge_sz = 72 * SCALE
    bx = (w * SCALE - badge_sz) // 2
    by = 66 * SCALE
    d.rounded_rectangle(
        [bx, by, bx + badge_sz, by + badge_sz],
        radius=18 * SCALE,
        fill=CARD_BG,
        outline=BORDER,
        width=SCALE,
    )
    draw_k_monogram(d, bx + 11 * SCALE, by + 11 * SCALE, 50 * SCALE)

    f_title = load_font(22 * SCALE, bold=True)
    f_sub = load_font(11 * SCALE, bold=False)
    f_foot = load_font(10 * SCALE, bold=False)

    title = "KitBW"
    tw = d.textlength(title, font=f_title)
    d.text(((w * SCALE - tw) / 2, 156 * SCALE), title, fill=FG, font=f_title)

    sub = "Native Windows browser"
    sw = d.textlength(sub, font=f_sub)
    d.text(((w * SCALE - sw) / 2, 186 * SCALE), sub, fill=SEC, font=f_sub)

    # Restrained accent pill divider
    px_w = 34 * SCALE
    d.rounded_rectangle(
        [(w * SCALE - px_w) // 2, 212 * SCALE, (w * SCALE + px_w) // 2, 215 * SCALE],
        radius=2 * SCALE,
        fill=ACCENT,
    )

    foot = "Low memory · x64 RC2"
    fw = d.textlength(foot, font=f_foot)
    d.text(((w * SCALE - fw) / 2, 282 * SCALE), foot, fill=SEC, font=f_foot)

    img = hi.resize((w, h), Image.Resampling.LANCZOS)
    img.save(OUT / "wizard_side.bmp", format="BMP")
    print(f"Saved {OUT / 'wizard_side.bmp'} ({img.size[0]}x{img.size[1]})")


def make_small_bmp():
    w, h = 55, 55
    hi = Image.new("RGB", (w * SCALE, h * SCALE), BG_BOT)
    d = ImageDraw.Draw(hi)
    d.rounded_rectangle(
        [2 * SCALE, 2 * SCALE, (w - 2) * SCALE, (h - 2) * SCALE],
        radius=12 * SCALE,
        fill=CARD_BG,
        outline=BORDER,
        width=SCALE,
    )
    draw_k_monogram(d, 9 * SCALE, 9 * SCALE, 37 * SCALE)
    img = hi.resize((w, h), Image.Resampling.LANCZOS)
    img.save(OUT / "wizard_small.bmp", format="BMP")
    print(f"Saved {OUT / 'wizard_small.bmp'} ({img.size[0]}x{img.size[1]})")


if __name__ == "__main__":
    make_side_bmp()
    make_small_bmp()
