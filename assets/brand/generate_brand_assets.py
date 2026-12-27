"""Generate KitBW brand explorations, editable master SVGs, preview sheet, and multi-res ICO."""
import struct
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

OUT = Path(__file__).resolve().parent
OUT.mkdir(parents=True, exist_ok=True)

# Cool charcoal & soft lavender primary brand tokens
CHARCOAL = (0x12, 0x13, 0x18, 255)
TOOLBAR = (0x1A, 0x1C, 0x24, 255)
RAISED = (0x23, 0x26, 0x31, 255)
LAVENDER = (0xB6, 0xA9, 0xF5, 255)
TEXT_PRI = (0xEE, 0xF0, 0xF6, 255)
MIDNIGHT = (0x0D, 0x11, 0x1A, 255)
SKY = (0x85, 0xC1, 0xF6, 255)
WHITE = (255, 255, 255, 255)

ICO_SIZES = [16, 20, 24, 32, 48, 64, 128, 256]


def write_svg_explorations():
    # Exploration A: Solid lavender rounded browser-tab silhouette with charcoal negative-space K
    svg_a = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>KitBW Mark — Exploration A (Solid Tab Cutout)</title>
  <!-- Rounded browser-tab silhouette (softer bottom corners, raised rounded top) -->
  <path d="M14 10 H50 A8 8 0 0 1 58 18 V48 A6 6 0 0 1 52 54 H12 A6 6 0 0 1 6 48 V18 A8 8 0 0 1 14 10 Z" fill="#B6A9F5"/>
  <!-- Bold geometric negative-space K -->
  <path d="M21 18 H29 V30 L40 18 H49 L35 32 L50 46 H40 L29 35 V46 H21 Z" fill="#121318"/>
</svg>
"""
    # Exploration B: Cool charcoal tile with crisp lavender tab outline and bold lavender K
    svg_b = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>KitBW Mark — Exploration B (Framed Tab Outline)</title>
  <rect x="6" y="10" width="52" height="44" rx="10" fill="#121318" stroke="#B6A9F5" stroke-width="4.5"/>
  <path d="M21 20 H28.5 V30 L39.5 20 H48 L34.5 32 L48.5 44 H39.5 L28.5 34.5 V44 H21 Z" fill="#B6A9F5"/>
</svg>
"""
    # Exploration C: Docked charcoal browser-tab badge with lavender top cap bar & high-contrast K (WINNER)
    svg_c = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>KitBW Mark — Exploration C (Docked Tab Cap, Primary Master)</title>
  <!-- Docked rounded browser-tab silhouette -->
  <path d="M14 8 H50 A10 10 0 0 1 60 18 V48 A8 8 0 0 1 52 56 H12 A8 8 0 0 1 4 48 V18 A10 10 0 0 1 14 8 Z" fill="#1A1C24"/>
  <!-- Soft lavender tab-top accent cap -->
  <path d="M14 8 H50 A10 10 0 0 1 60 18 V19 H4 V18 A10 10 0 0 1 14 8 Z" fill="#B6A9F5"/>
  <!-- Crisp subtle edge -->
  <path d="M14 9 H50 A9 9 0 0 1 59 18 V48 A7 7 0 0 1 52 55 H12 A7 7 0 0 1 5 48 V18 A9 9 0 0 1 14 9 Z" fill="none" stroke="#3E4254" stroke-width="2"/>
  <!-- Bold geometric K: vertical stem in primary light, diagonals in soft lavender -->
  <rect x="19" y="24" width="8" height="25" rx="2" fill="#EEF0F6"/>
  <path d="M27 36 L41 24 H49 L34 36.5 L49.5 49 H41 L27 37.5 Z" fill="#B6A9F5"/>
</svg>
"""
    svg_mono = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <title>KitBW Mark — Monochrome Master</title>
  <path d="M14 8 H50 A10 10 0 0 1 60 18 V48 A8 8 0 0 1 52 56 H12 A8 8 0 0 1 4 48 V18 A10 10 0 0 1 14 8 Z" fill="currentColor"/>
  <rect x="19" y="19" width="8" height="28" rx="2" fill="#121318"/>
  <path d="M27 32.5 L40 19 H49 L34.5 33 L49.5 47 H40.5 L27 34 Z" fill="#121318"/>
</svg>
"""
    svg_wordmark = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 64" width="240" height="64">
  <title>KitBW Wordmark Lockup</title>
  <g transform="translate(4,4) scale(0.875)">
    <path d="M14 8 H50 A10 10 0 0 1 60 18 V48 A8 8 0 0 1 52 56 H12 A8 8 0 0 1 4 48 V18 A10 10 0 0 1 14 8 Z" fill="#1A1C24"/>
    <path d="M14 8 H50 A10 10 0 0 1 60 18 V19 H4 V18 A10 10 0 0 1 14 8 Z" fill="#B6A9F5"/>
    <path d="M14 9 H50 A9 9 0 0 1 59 18 V48 A7 7 0 0 1 52 55 H12 A7 7 0 0 1 5 48 V18 A9 9 0 0 1 14 9 Z" fill="none" stroke="#3E4254" stroke-width="2"/>
    <rect x="19" y="24" width="8" height="25" rx="2" fill="#EEF0F6"/>
    <path d="M27 36 L41 24 H49 L34 36.5 L49.5 49 H41 L27 37.5 Z" fill="#B6A9F5"/>
  </g>
  <text x="72" y="42" font-family="Segoe UI, sans-serif" font-size="34" font-weight="700" fill="#EEF0F6" letter-spacing="-0.5">Kit<tspan fill="#B6A9F5">BW</tspan></text>
</svg>
"""
    (OUT / "exploration_a_solid_cutout.svg").write_text(svg_a, encoding="utf-8")
    (OUT / "exploration_b_stroke_frame.svg").write_text(svg_b, encoding="utf-8")
    (OUT / "exploration_c_filled_badge.svg").write_text(svg_c, encoding="utf-8")
    (OUT / "kitbw_mark_color.svg").write_text(svg_c, encoding="utf-8")
    (OUT / "kitbw_mark_mono.svg").write_text(svg_mono, encoding="utf-8")
    (OUT / "kitbw_wordmark.svg").write_text(svg_wordmark, encoding="utf-8")


def draw_exploration(variant: str, size: int) -> Image.Image:
    # Supersample 8x for crisp edges on all sizes (16x16 gets extra bold proportions)
    ss = 8
    W = size * ss
    img = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    sc = lambda v: int(round(v * W / 64.0))
    small = size <= 20

    if variant == "A":
        # Solid lavender rounded tab silhouette with charcoal K cutout
        d.rounded_rectangle([sc(4), sc(7), sc(60), sc(57)], radius=sc(12), fill=LAVENDER)
        if small:
            d.rectangle([sc(18), sc(16), sc(28), sc(48)], fill=CHARCOAL)
            d.polygon([(sc(28), sc(31)), (sc(41), sc(16)), (sc(51), sc(16)), (sc(35), sc(32)), (sc(52), sc(48)), (sc(41), sc(48)), (sc(28), sc(34))], fill=CHARCOAL)
        else:
            d.rectangle([sc(19), sc(17), sc(28), sc(47)], fill=CHARCOAL)
            d.polygon([(sc(28), sc(31)), (sc(41), sc(17)), (sc(50), sc(17)), (sc(35), sc(32)), (sc(50.5), sc(47)), (sc(41), sc(47)), (sc(28), sc(33.5))], fill=CHARCOAL)
    elif variant == "B":
        # Charcoal rounded tab with crisp lavender outline & lavender K
        stroke_w = sc(6.5 if small else 4.8)
        d.rounded_rectangle([sc(5), sc(8), sc(59), sc(56)], radius=sc(11), fill=CHARCOAL, outline=LAVENDER, width=stroke_w)
        d.rectangle([sc(19), sc(19), sc(27.5), sc(45)], fill=LAVENDER)
        d.polygon([(sc(27.5), sc(31)), (sc(39.5), sc(19)), (sc(48.5), sc(19)), (sc(34.5), sc(32)), (sc(49), sc(45)), (sc(39.5), sc(45)), (sc(27.5), sc(33.5))], fill=LAVENDER)
    else:
        # Variant C (Primary Winner): Docked charcoal browser-tab badge + lavender top cap + white stem & lavender K arms
        d.rounded_rectangle([sc(4), sc(6), sc(60), sc(58)], radius=sc(12), fill=TOOLBAR)
        # Top cap accent clip inside tab
        cap = Image.new("RGBA", (W, W), (0, 0, 0, 0))
        cd = ImageDraw.Draw(cap)
        cap_h = sc(19 if small else 17)
        cd.rounded_rectangle([sc(4), sc(6), sc(60), sc(58)], radius=sc(12), fill=LAVENDER)
        mask = Image.new("L", (W, W), 0)
        ImageDraw.Draw(mask).rectangle([0, 0, W, cap_h], fill=255)
        img.paste(cap, (0, 0), mask)
        # Crisp subtle edge stroke (stronger on small sizes so silhouette pops in Explorer/taskbar)
        edge_col = (0x4D, 0x52, 0x6A, 255) if small else (0x3E, 0x42, 0x54, 255)
        d = ImageDraw.Draw(img)
        d.rounded_rectangle([sc(4), sc(6), sc(60), sc(58)], radius=sc(12), outline=edge_col, width=max(ss, sc(2.2)))
        # Geometric K (slightly heavier at <=20px for razor-sharp readability)
        if small:
            d.rounded_rectangle([sc(16), sc(22), sc(26), sc(51)], radius=sc(1.5), fill=TEXT_PRI)
            d.polygon([(sc(26), sc(35.5)), (sc(41), sc(22)), (sc(51), sc(22)), (sc(34), sc(36.5)), (sc(51.5), sc(51)), (sc(41), sc(51)), (sc(26), sc(38))], fill=LAVENDER)
        else:
            d.rounded_rectangle([sc(18), sc(23), sc(27), sc(50)], radius=sc(2), fill=TEXT_PRI)
            d.polygon([(sc(27), sc(35.5)), (sc(41), sc(23)), (sc(49.5), sc(23)), (sc(34.5), sc(36.5)), (sc(50), sc(50)), (sc(41), sc(50)), (sc(27), sc(38))], fill=LAVENDER)

    return img.resize((size, size), Image.Resampling.LANCZOS)


def build_ico(path: Path, variant: str = "C"):
    """Write a standard PNG-encoded multi-resolution Windows ICO (16..256 px)."""
    import io
    png_blobs = []
    for sz in ICO_SIZES:
        im = draw_exploration(variant, sz)
        buf = io.BytesIO()
        im.save(buf, format="PNG")
        png_blobs.append((sz, buf.getvalue()))

    header = struct.pack("<HHH", 0, 1, len(png_blobs))
    entries = bytearray()
    offset = 6 + 16 * len(png_blobs)
    for sz, blob in png_blobs:
        w = 0 if sz >= 256 else sz
        h = 0 if sz >= 256 else sz
        entries.extend(struct.pack("<BBBBHHII", w, h, 0, 0, 1, 32, len(blob), offset))
        offset += len(blob)

    data = header + bytes(entries) + b"".join(b for _, b in png_blobs)
    path.write_bytes(data)
    print(f"Wrote {path} ({len(data)} bytes, sizes={ICO_SIZES})")


def build_preview_sheet(path: Path):
    sizes = [16, 24, 32, 64]
    W, H = 900, 440
    sheet = Image.new("RGBA", (W, H), (0x12, 0x13, 0x18, 255))
    d = ImageDraw.Draw(sheet)
    try:
        font = ImageFont.truetype("C:/Windows/Fonts/segoeuib.ttf", 18)
        small_f = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 14)
    except Exception:
        font = ImageFont.load_default()
        small_f = font

    d.text((28, 20), "KitBW Icon Explorations — 16 / 24 / 32 / 64 px on Graphite & Midnight", fill=TEXT_PRI, font=font)
    labels = [
        ("A", "A · Solid Tab Cutout"),
        ("B", "B · Framed Outline"),
        ("C", "C · Docked Tab Cap  (Selected)"),
    ]
    for row_i, (var, title) in enumerate(labels):
        y = 74 + row_i * 116
        d.text((28, y + 6), title, fill=LAVENDER if var == "C" else TEXT_PRI, font=small_f)
        # Graphite swatch card
        d.rounded_rectangle([260, y - 6, 560, y + 86], radius=10, fill=(0x12, 0x13, 0x18, 255), outline=(0x3E, 0x42, 0x54, 255), width=2 if var == "C" else 1)
        # Midnight swatch card
        d.rounded_rectangle([580, y - 6, 880, y + 86], radius=10, fill=MIDNIGHT, outline=(0x39, 0x46, 0x64, 255), width=2 if var == "C" else 1)
        for bg_x in (260, 580):
            cx = bg_x + 28
            for sz in sizes:
                ic = draw_exploration(var, sz)
                sheet.alpha_composite(ic, (cx, y + 40 - sz // 2))
                d.text((cx + max(0, sz // 2 - 8), y + 66), str(sz), fill=(0xA5, 0xAD, 0xBF, 255), font=small_f)
                cx += sz + 28

    sheet.convert("RGB").save(path)
    print(f"Wrote {path}")


if __name__ == "__main__":
    write_svg_explorations()
    build_preview_sheet(OUT / "explorations_preview.png")
    build_ico(OUT / "kitbw.ico", variant="C")
    # Export primary 64px PNG preview too
    draw_exploration("C", 64).save(OUT / "kitbw_mark_64.png")
