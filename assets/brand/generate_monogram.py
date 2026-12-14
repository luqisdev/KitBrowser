"""Generate refined KitBW two-piece K monogram SVGs, preview sheet, and multi-resolution ICO."""
import io
import struct
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

OUT = Path(__file__).resolve().parent
OUT.mkdir(parents=True, exist_ok=True)

CHARCOAL = (0x12, 0x13, 0x18, 255)
TILE_BG = (0x17, 0x19, 0x22, 255)
LAVENDER = (0xB6, 0xA9, 0xF5, 255)
TEXT_PRI = (0xEE, 0xF0, 0xF6, 255)
MIDNIGHT = (0x0D, 0x11, 0x1A, 255)
SKY = (0x85, 0xC1, 0xF6, 255)

ICO_SIZES = [16, 20, 24, 32, 48, 64, 128, 256]


def write_svgs():
    svg_color = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>KitBW Two-Piece K Monogram (Full Color)</title>
  <!-- Piece 1: Short upright rounded stem -->
  <rect x="11" y="10" width="13" height="44" rx="5.5" fill="#EEF0F6"/>
  <!-- Piece 2: Folded diagonal chevron/ribbon with negative space gap forming K -->
  <path d="M53 10 H38.5 L26.5 29.5 Q25 32 26.5 34.5 L38.5 54 H53 L39.5 32 Z" fill="#B6A9F5"/>
</svg>
"""
    svg_mono = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>KitBW Two-Piece K Monogram (Monochrome)</title>
  <rect x="11" y="10" width="13" height="44" rx="5.5" fill="currentColor"/>
  <path d="M53 10 H38.5 L26.5 29.5 Q25 32 26.5 34.5 L38.5 54 H53 L39.5 32 Z" fill="currentColor"/>
</svg>
"""
    svg_wordmark = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 64" width="240" height="64">
  <title>KitBW Wordmark Lockup</title>
  <g transform="translate(2,4) scale(0.875)">
    <rect x="11" y="10" width="13" height="44" rx="5.5" fill="#EEF0F6"/>
    <path d="M53 10 H38.5 L26.5 29.5 Q25 32 26.5 34.5 L38.5 54 H53 L39.5 32 Z" fill="#B6A9F5"/>
  </g>
  <text x="68" y="42" font-family="Segoe UI, sans-serif" font-size="34" font-weight="700" fill="#EEF0F6" letter-spacing="-0.5">Kit<tspan fill="#B6A9F5">BW</tspan></text>
</svg>
"""
    (OUT / "kitbw_mark_color.svg").write_text(svg_color, encoding="utf-8")
    (OUT / "kitbw_mark_mono.svg").write_text(svg_mono, encoding="utf-8")
    (OUT / "kitbw_wordmark.svg").write_text(svg_wordmark, encoding="utf-8")


def draw_monogram(size: int, with_tile: bool = True, accent=LAVENDER, stem_col=TEXT_PRI, mono: bool = False) -> Image.Image:
    ss = 8
    W = size * ss
    img = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    sc = lambda v: int(round(v * W / 64.0))

    if with_tile:
        # Subtle dark tile for contrast in Explorer/taskbar; monogram remains dominant shape
        d.rounded_rectangle([sc(2), sc(2), sc(62), sc(62)], radius=sc(14), fill=TILE_BG)

    c_stem = accent if mono else stem_col
    c_arm = accent

    if size <= 20:
        # Slightly bolder proportions & wider gap for razor-sharp 16x16 readability
        d.rounded_rectangle([sc(10), sc(9), sc(24), sc(55)], radius=sc(4.5), fill=c_stem)
        d.polygon([
            (sc(55), sc(9)),
            (sc(39), sc(9)),
            (sc(27), sc(32)),
            (sc(39), sc(55)),
            (sc(55), sc(55)),
            (sc(41), sc(32)),
        ], fill=c_arm)
    else:
        d.rounded_rectangle([sc(11), sc(10), sc(24), sc(54)], radius=sc(5.5), fill=c_stem)
        d.polygon([
            (sc(53), sc(10)),
            (sc(38.5), sc(10)),
            (sc(26.5), sc(32)),
            (sc(38.5), sc(54)),
            (sc(53), sc(54)),
            (sc(39.5), sc(32)),
        ], fill=c_arm)

    return img.resize((size, size), Image.Resampling.LANCZOS)


def build_ico(path: Path):
    blobs = []
    for sz in ICO_SIZES:
        im = draw_monogram(sz, with_tile=True, accent=LAVENDER, stem_col=TEXT_PRI)
        buf = io.BytesIO()
        im.save(buf, format="PNG")
        blobs.append((sz, buf.getvalue()))
    header = struct.pack("<HHH", 0, 1, len(blobs))
    entries = bytearray()
    offset = 6 + 16 * len(blobs)
    for sz, b in blobs:
        w = 0 if sz >= 256 else sz
        h = 0 if sz >= 256 else sz
        entries.extend(struct.pack("<BBBBHHII", w, h, 0, 0, 1, 32, len(b), offset))
        offset += len(b)
    data = header + bytes(entries) + b"".join(b for _, b in blobs)
    path.write_bytes(data)
    print(f"Wrote {path} ({len(data)} bytes, sizes={ICO_SIZES})")


def build_preview_sheet(path: Path):
    sizes = [16, 24, 32, 64]
    W, H = 900, 340
    sheet = Image.new("RGBA", (W, H), CHARCOAL)
    d = ImageDraw.Draw(sheet)
    try:
        font = ImageFont.truetype("C:/Windows/Fonts/segoeuib.ttf", 18)
        small_f = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 14)
    except Exception:
        font = ImageFont.load_default()
        small_f = font

    d.text((28, 20), "KitBW Refined Two-Piece K Monogram — 16 / 24 / 32 / 64 px", fill=TEXT_PRI, font=font)
    rows = [
        ("Graphite (Color)", (0x12, 0x13, 0x18, 255), LAVENDER, TEXT_PRI, False, False),
        ("Midnight (Color)", MIDNIGHT, SKY, (0xEC, 0xF1, 0xFA, 255), False, False),
        ("Single-Color Mono", (0x1A, 0x1C, 0x24, 255), TEXT_PRI, TEXT_PRI, True, False),
    ]
    for ri, (label, bg, acc, st, mono, tile) in enumerate(rows):
        y = 70 + ri * 86
        d.text((28, y + 20), label, fill=TEXT_PRI, font=small_f)
        d.rounded_rectangle([240, y, 870, y + 72], radius=10, fill=bg, outline=(0x3E, 0x42, 0x54, 255), width=1)
        cx = 290
        for sz in sizes:
            ic = draw_monogram(sz, with_tile=tile, accent=acc, stem_col=st, mono=mono)
            sheet.alpha_composite(ic, (cx, y + 36 - sz // 2))
            d.text((cx + max(0, sz // 2 - 7), y + 54), str(sz), fill=(0xA5, 0xAD, 0xBF, 255), font=small_f)
            cx += sz + 78

    sheet.convert("RGB").save(path)
    print(f"Wrote {path}")


if __name__ == "__main__":
    write_svgs()
    build_ico(OUT / "kitbw.ico")
    build_preview_sheet(OUT / "monogram_preview.png")
    draw_monogram(64, with_tile=False).save(OUT / "kitbw_mark_64.png")
