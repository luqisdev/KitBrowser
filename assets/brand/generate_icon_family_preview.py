"""Generate a preview sheet for the unified KitBW rounded geometric icon family.

Mirrors the exact 20-unit grid coordinates and round-cap/round-join stroke style
used by `src/ui.rs` (`create_rounded_icon_pen` + `draw_icon_*`).
"""
import math
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

OUT = Path(__file__).parent / "icon_family_preview.png"

SCALE = 4  # 4x supersampling for crisp anti-aliased rendering


def _line(d, pts, col, w):
    for i in range(len(pts) - 1):
        d.line([pts[i], pts[i + 1]], fill=col, width=max(1, int(round(w))))
    r = max(0.5, w * 0.5)
    for x, y in pts:
        d.ellipse([x - r, y - r, x + r, y + r], fill=col)


def _poly(d, pts, col, w, close=False):
    p = list(pts) + ([pts[0]] if close else [])
    _line(d, p, col, w)


def draw_icon(d, name, ox, oy, sz, col, accent, sw_px=1.6):
    g = lambda u, v: (ox + u * sz / 20.0, oy + v * sz / 20.0)
    w = sw_px * SCALE

    if name == "back":
        _line(d, [g(15, 10), g(5, 10)], col, w)
        _line(d, [g(10, 5), g(5, 10), g(10, 15)], col, w)
    elif name == "forward":
        _line(d, [g(5, 10), g(15, 10)], col, w)
        _line(d, [g(10, 5), g(15, 10), g(10, 15)], col, w)
    elif name == "reload":
        pts = []
        for i in range(28):
            a = math.radians(-50 + i * (300.0 / 27.0))
            pts.append(g(10 + 5.5 * math.cos(a), 10 + 5.5 * math.sin(a)))
        _line(d, pts, col, w)
        ex, ey = pts[-1]
        _line(d, [(ex - 0.14 * sz, ey + 0.02 * sz), (ex, ey), (ex + 0.01 * sz, ey - 0.14 * sz)], col, w)
    elif name == "close":
        _line(d, [g(6, 6), g(14, 14)], col, w)
        _line(d, [g(14, 6), g(6, 14)], col, w)
    elif name == "plus":
        _line(d, [g(10, 5), g(10, 15)], col, w)
        _line(d, [g(5, 10), g(15, 10)], col, w)
    elif name == "chevron":
        _line(d, [g(8, 5), g(13, 10), g(8, 15)], col, w)
    elif name == "search":
        cx, cy = g(9, 9)
        r = sz * 4.5 / 20.0
        d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=col, width=max(1, int(round(w))))
        _line(d, [g(12.3, 12.3), g(16, 16)], col, w)
    elif name == "star":
        pts = []
        for i in range(10):
            a = math.radians(-90 + i * 36)
            rad = 6.0 if i % 2 == 0 else 2.6
            pts.append(g(10 + rad * math.cos(a), 10.2 + rad * math.sin(a)))
        d.polygon(pts, fill=accent, outline=accent)
        _poly(d, pts, accent, w * 0.65, close=True)
    elif name == "menu":
        for v in (6, 10, 14):
            _line(d, [g(4.5, v), g(15.5, v)], col, w)
    elif name == "bookmarks":
        pts = [g(5, 3), g(15, 3), g(15, 17), g(10, 13), g(5, 17)]
        _poly(d, pts, col, w, close=True)
    elif name == "history":
        pts = []
        for i in range(28):
            a = math.radians(150 - i * (300.0 / 27.0))
            pts.append(g(10 + 6.5 * math.cos(a), 10 + 6.5 * math.sin(a)))
        _line(d, pts, col, w)
        _line(d, [g(3.5, 4.5), g(3.8, 8.8), g(7.8, 8.4)], col, w)
        _line(d, [g(10, 6.2), g(10, 10.2), g(13.0, 12.0)], col, w)
    elif name == "downloads":
        _line(d, [g(10, 3.2), g(10, 12.8)], col, w)
        _line(d, [g(6.2, 9.2), g(10, 13.0), g(13.8, 9.2)], col, w)
        _line(d, [g(3.5, 12.5), g(3.5, 16.5), g(16.5, 16.5), g(16.5, 12.5)], col, w)
    elif name == "settings":
        cx, cy = g(10, 10)
        ro = sz * 5.3 / 20.0
        ri = sz * 2.4 / 20.0
        d.ellipse([cx - ro, cy - ro, cx + ro, cy + ro], outline=col, width=max(1, int(round(w))))
        d.ellipse([cx - ri, cy - ri, cx + ri, cy + ri], outline=col, width=max(1, int(round(w * 0.85))))
        for i in range(8):
            a = math.radians(i * 45)
            p1 = g(10 + 5.3 * math.cos(a), 10 + 5.3 * math.sin(a))
            p2 = g(10 + 7.5 * math.cos(a), 10 + 7.5 * math.sin(a))
            _line(d, [p1, p2], col, w * 1.15)
    elif name == "check":
        _line(d, [g(4, 10), g(8, 14), g(16, 6)], accent, w * 1.1)


ICONS = [
    ("back", "Back"),
    ("forward", "Forward"),
    ("reload", "Reload"),
    ("close", "Close"),
    ("plus", "New Tab"),
    ("chevron", "Overflow"),
    ("search", "Search"),
    ("star", "Bookmark"),
    ("menu", "Menu"),
    ("bookmarks", "Bookmarks"),
    ("history", "History"),
    ("downloads", "Downloads"),
    ("settings", "Settings"),
    ("check", "Done"),
]


def load_font(px):
    for fp in (
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ):
        try:
            return ImageFont.truetype(fp, px)
        except OSError:
            pass
    return ImageFont.load_default()


def render_sheet():
    W, H = 1120, 470
    hi = Image.new("RGB", (W * SCALE, H * SCALE), (18, 19, 24))
    d = ImageDraw.Draw(hi)

    f_title = load_font(18 * SCALE)
    f_sub = load_font(12 * SCALE)
    f_lbl = load_font(11 * SCALE)

    d.text((28 * SCALE, 18 * SCALE), "KitBW Rounded Geometric Icon Family (20-unit grid, round caps & joins)", fill=(238, 240, 246), font=f_title)
    d.text((28 * SCALE, 44 * SCALE), "14 unified native vector icons shared across toolbar, tabs, address suggestions, floating menu, Settings, and Downloads.", fill=(165, 173, 191), font=f_sub)

    panels = [
        ("Graphite", (26, 28, 36), (238, 240, 246), (165, 173, 191), (182, 169, 245), (50, 54, 70), 78),
        ("Midnight", (20, 26, 40), (233, 238, 247), (154, 168, 194), (133, 193, 246), (44, 56, 82), 270),
    ]

    for title, bg, fg, sec, acc, border, py in panels:
        d.rounded_rectangle(
            [24 * SCALE, py * SCALE, (W - 24) * SCALE, (py + 174) * SCALE],
            radius=12 * SCALE,
            fill=bg,
            outline=border,
            width=1 * SCALE,
        )
        d.text((40 * SCALE, (py + 12) * SCALE), f"{title}  •  18 px (UI) / 24 px / 36 px", fill=acc, font=f_sub)

        col_w = (W - 88) / len(ICONS)
        for i, (name, label) in enumerate(ICONS):
            cx = 44 + i * col_w + col_w * 0.5
            # 18 px
            draw_icon(d, name, (cx - 9) * SCALE, (py + 44) * SCALE, 18 * SCALE, fg, acc, sw_px=1.5)
            # 24 px
            draw_icon(d, name, (cx - 12) * SCALE, (py + 76) * SCALE, 24 * SCALE, fg, acc, sw_px=1.8)
            # 36 px
            draw_icon(d, name, (cx - 18) * SCALE, (py + 114) * SCALE, 36 * SCALE, fg, acc, sw_px=2.2)

            tw = d.textlength(label, font=f_lbl)
            d.text((cx * SCALE - tw / 2, (py + 152) * SCALE), label, fill=sec, font=f_lbl)

    img = hi.resize((W, H), Image.Resampling.LANCZOS)
    img.save(OUT)
    print(f"Saved {OUT} ({img.size[0]}x{img.size[1]})")


if __name__ == "__main__":
    render_sheet()
