"""Generate fcompare's application icon set from one vector-ish drawing.

Run:  python tools/generate_assets.py
Requires Pillow + numpy.  Only the generated files are committed; this script
is kept so the mark can be re-rendered at any size.
"""

from __future__ import annotations

import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "apps" / "fcompare-desktop" / "assets"
OUT.mkdir(parents=True, exist_ok=True)

N = 2048  # supersampled master


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def gradient_square() -> Image.Image:
    """A rounded teal tile with a soft aurora glow in the upper-left."""
    yy, xx = np.mgrid[0:N, 0:N].astype(np.float32) / (N - 1)
    # Diagonal mix between deep petrol and bright sea-glass.
    t = np.clip(0.15 + 0.62 * yy + 0.28 * xx, 0.0, 1.0)[..., None]
    top = np.array([9, 78, 73], dtype=np.float32)
    bottom = np.array([22, 163, 148], dtype=np.float32)
    rgb = top * (1.0 - t) + bottom * t
    # Luminous glow.
    glow = np.exp(-(((xx - 0.18) ** 2 + (yy - 0.10) ** 2) / 0.16))[..., None]
    rgb = rgb + glow * np.array([34, 120, 92], dtype=np.float32)
    # Gentle vignette.
    v = np.clip(((xx - 0.5) ** 2 + (yy - 0.5) ** 2) * 1.15, 0, 1)[..., None]
    rgb = rgb * (1.0 - 0.22 * v)
    rgb = np.clip(rgb, 0, 255).astype(np.uint8)
    tile = Image.fromarray(rgb, "RGB").convert("RGBA")
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).rounded_rectangle((40, 40, N - 40, N - 40), radius=430, fill=255)
    tile.putalpha(mask)
    return tile


def draw_round_line(draw: ImageDraw.ImageDraw, box, radius, fill):
    draw.rounded_rectangle(box, radius=radius, fill=fill)


def draw_mark() -> Image.Image:
    img = gradient_square()
    shadow = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    # Soft cast shadows for the two sheets.
    sd.rounded_rectangle((236, 344, 812, 1684), radius=132, fill=(0, 36, 38, 100))
    shadow = shadow.filter(ImageFilter.GaussianBlur(46))
    img = Image.alpha_composite(img, shadow)

    d = ImageDraw.Draw(img)
    s = N / 1024.0

    def S(*vals):
        return tuple(int(round(v * s)) for v in vals)

    # Back sheet: translucent glass, a cooler echo on the right.
    glass = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    gd = ImageDraw.Draw(glass)
    gd.rounded_rectangle(S(548, 252, 844, 776), radius=56 * s, fill=(206, 252, 239, 165))
    gd.rounded_rectangle(S(548, 252, 844, 776), radius=56 * s, outline=(240, 255, 250, 130), width=int(10 * s))
    # Cut a notch to make the sheet read as a document rather than a rounded block.
    gd.polygon([S(760, 252), S(844, 336), S(844, 292), S(800, 252)], fill=(11, 86, 80, 0))
    img = Image.alpha_composite(img, glass)
    d = ImageDraw.Draw(img)

    # Right sheet's change bars.
    ink = (11, 83, 77, 255)
    soft = (31, 122, 111, 230)
    amber = (250, 178, 41, 255)
    for y, w in ((372, 170), (456, 170), (540, 112), (650, 170), (734, 100)):
        d.rounded_rectangle(S(602, y, 602 + w, y + 28), radius=14 * s, fill=soft)
    # The row that differs: a warm bar.
    d.rounded_rectangle(S(602, 540, 770, 568), radius=14 * s, fill=amber)

    # Left sheet, crisp paper white.
    d.rounded_rectangle(S(188, 246, 512, 788), radius=62 * s, fill=(244, 255, 250, 255))
    # Folded corner accent (top-right) is suggested by a small warm wedge.
    d.polygon([S(446, 246), S(512, 312), S(512, 290), S(468, 246)], fill=(209, 245, 235, 255))
    for y, w, col in ((360, 170, (14, 92, 84, 255)), (446, 170, (14, 92, 84, 255)),
                      (532, 170, (14, 92, 84, 255)), (618, 112, (20, 130, 116, 255))):
        d.rounded_rectangle(S(252, y, 252 + w, y + 30), radius=15 * s, fill=col)

    # Feather quill, drawn as a golden leaf-shaped sweep between the sheets.
    # The body is built from two cubic curves so it reads as a feather, not a slash.
    def cubic(p0, p1, p2, p3, n=64):
        pts = []
        for i in range(n + 1):
            t = i / n
            u = 1 - t
            x = u ** 3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t ** 3 * p3[0]
            y = u ** 3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t ** 3 * p3[1]
            pts.append((x * s, y * s))
        return pts

    feather = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    fd = ImageDraw.Draw(feather)
    left_edge = cubic((478, 930), (355, 742), (438, 426), (694, 170))
    right_edge = cubic((694, 170), (755, 440), (640, 760), (478, 930))
    fd.polygon(left_edge + right_edge, fill=(255, 197, 62, 255))
    # Light catches the upper half of the vane.
    lighter = cubic((486, 814), (430, 640), (486, 430), (644, 248))
    lighter += cubic((644, 248), (668, 410), (606, 646), (500, 834))
    fd.polygon(lighter, fill=(255, 217, 122, 255))
    # Shaft, a deep teal line through the feather.
    shaft = cubic((488, 906), (514, 694), (568, 456), (678, 196))
    fd.line(shaft, fill=(9, 78, 73, 255), width=int(25 * s), joint="curve")
    # Notches: the quill silhouette.
    for i in (22, 38, 54):
        px, py = left_edge[i]
        fd.line([(px, py), (px + 44 * s, py - 20 * s)], fill=(255, 197, 62, 255), width=int(16 * s))
    img = Image.alpha_composite(img, feather)
    d = ImageDraw.Draw(img)

    # Tiny highlight glint near the tip.
    d.ellipse(S(672, 150, 700, 178), fill=(255, 242, 196, 230))
    return img


def main() -> None:
    master = draw_mark()
    # Master reference (re-sizable) and each requested Windows size.
    master.save(OUT / "icon-1024.png", optimize=True)
    for size in (16, 20, 24, 32, 40, 48, 64, 128, 256, 512, 1024):
        icon = master.resize((size, size), Image.Resampling.LANCZOS)
        icon.save(OUT / f"icon-{size}.png", optimize=True)
    ico_base = master.resize((256, 256), Image.Resampling.LANCZOS)
    ico_base.save(OUT / "fcompare.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
    print("generated", OUT)


if __name__ == "__main__":
    main()
