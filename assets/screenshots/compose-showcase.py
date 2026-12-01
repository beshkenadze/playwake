# /// script
# requires-python = ">=3.12"
# dependencies = ["pillow==12.2.0", "aggdraw==1.4.1", "imagequant==1.1.6"]
# ///
"""Render the Playwake README showcase with `uv run assets/screenshots/compose-showcase.py`.

The full-size input PNGs in showcase-sources come from docs/screenshots
(87c5ae8, Deck) and docs/screenshots-apple (b5590d2, iPhone and Mac).
Use --font /path/to/Inter-Medium.ttf where SF Pro or Inter is unavailable.
"""

import argparse
import io
from pathlib import Path

import aggdraw
import imagequant
from PIL import Image, ImageDraw, ImageFilter, ImageFont, ImageOps


ASSETS = Path(__file__).resolve().parents[1]
SIZE = (2400, 1260)
SCALE = 2
BYTE_LIMIT = 700_000
TAGLINE = "Stream your Xbox, the cloud and your PC"


def pixels(rect):
    return tuple(round(value * SCALE) for value in rect)


def inset(rect, amount):
    x, y, w, h = rect
    return x + amount, y + amount, w - 2 * amount, h - 2 * amount


def bounds(rect):
    x, y, w, h = rect
    return x, y, x + w, y + h


def fade(image, center, size, color, strength):
    """Paint an elliptical light with a continuous falloff at its edge."""
    width, height = image.size
    cx, cy = center
    rx, ry = size
    alpha = Image.new("L", image.size)
    alpha.putdata([
        round(strength * max(0, 1 - ((x - cx) / rx) ** 2 - ((y - cy) / ry) ** 2) ** 2)
        for y in range(height) for x in range(width)
    ])
    image.paste(color, (0, 0), alpha)


def backdrop(alternate):
    # Broad rays and dark, angular planes echo the Steam hero art.
    w, h = SIZE[0] // 4, SIZE[1] // 4
    base = Image.new("RGB", (w, h), "#071619")
    fade(base, (385, 170), (437, 264), "#1a6054", 177)
    fade(base, (167, 107), (300, 225), "#15505a", 100)
    glow = Image.new("RGBA", base.size)
    draw = ImageDraw.Draw(glow)
    if alternate:
        draw.polygon([(304, 0), (600, 0), (600, 126), (421, 177)], fill=(2, 15, 20, 98))
        draw.polygon([(600, 172), (600, 315), (219, 315)], fill=(5, 23, 24, 85))
    else:
        draw.polygon([(0, 20), (299, 0), (600, 0), (600, 38), (0, 214)], fill=(3, 18, 22, 71))
        draw.polygon([(0, 254), (600, 99), (600, 315), (0, 315)], fill=(4, 25, 27, 80))
    base = Image.alpha_composite(base.convert("RGBA"), glow.filter(ImageFilter.GaussianBlur(6))).convert("RGB")
    fade(base, (318, 278), (327, 34), "#36a782", 94)
    fade(base, (428, 258), (180, 39), "#19968d", 62)
    return base.resize(pixels(SIZE), Image.Resampling.BICUBIC)


def vertical_gradient(size, top, bottom):
    return ImageOps.colorize(Image.linear_gradient("L"), top, bottom).resize(size, Image.Resampling.BILINEAR)


def rounded_mask(size, radius):
    mask = Image.new("L", size)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size[0] - 1, size[1] - 1), radius * SCALE, fill=255)
    return mask


def shape_mask(commands, rect):
    """Rasterize a Bézier silhouette in the rectangle's local coordinates."""
    mask = Image.new("L", pixels(rect[2:]))
    path = aggdraw.Path()
    for verb, *coords in commands:
        getattr(path, verb)(*pixels(coords))
    context = aggdraw.Draw(mask)
    context.path(path, aggdraw.Brush(255))
    context.flush()
    return mask


class Canvas:
    def __init__(self, alternate):
        self.image = backdrop(alternate)
        self.draw = ImageDraw.Draw(self.image)

    def round(self, rect, radius, fill, outline=None, width=1):
        self.draw.rounded_rectangle(pixels(bounds(rect)), radius * SCALE, fill, outline, width * SCALE)

    def circle(self, x, y, r, fill, outline=None):
        self.draw.ellipse(pixels((x - r, y - r, x + r, y + r)), fill, outline, SCALE)

    def shadow(self, rect, mask, offset, blur, strength):
        # Pad before blurring so the shadow gets a soft edge on all four sides.
        pad = blur * 3 * SCALE
        x, y, w, h = pixels(rect)
        shadow = Image.new("L", (w + 2 * pad, h + 2 * pad))
        shadow.paste(mask, (pad, pad))
        shadow = shadow.filter(ImageFilter.GaussianBlur(blur * SCALE)).point(
            [round(value * strength / 255) for value in range(256)]
        )
        self.image.paste("#02070b", (x - pad, y - pad + offset * SCALE), shadow)

    def finish(self, rect, mask, top, bottom):
        self.image.paste(vertical_gradient(mask.size, top, bottom), pixels(rect[:2]), mask)

    def screen(self, rect, radius, source):
        size = pixels(rect[2:])
        fitted = ImageOps.contain(source, size, Image.Resampling.LANCZOS)
        display = Image.new("RGB", size, "#0c1112")
        display.paste(fitted, ((size[0] - fitted.width) // 2, (size[1] - fitted.height) // 2))
        self.image.paste(display, pixels(rect[:2]), rounded_mask(size, radius))


def laptop(canvas, x, y, w, source):
    screen_w = w - 34
    screen_h = round(screen_w * source.height / source.width)
    lid = (x, y, w, screen_h + 51)
    mask = rounded_mask(pixels(lid[2:]), 27)
    canvas.shadow(lid, mask, 27, 31, 220)
    canvas.finish(lid, mask, "#677d7e", "#253439")
    canvas.round(inset(lid, 3), 24, "#0b1114", "#34444a")
    canvas.screen((x + 17, y + 29, screen_w, screen_h), 6, source)
    canvas.circle(x + w / 2, y + 15, 3.5, "#1e2d38", "#0a0e10")

    # The silver lip, hinge line and finger recess are projected from the front.
    foot_y = y + lid[3] - 6
    foot_w = w + 160
    foot = (x - 80, foot_y, foot_w, 36)
    bevel = [("moveto", 2, 11), ("lineto", 69, 0), ("lineto", foot_w - 69, 0),
             ("lineto", foot_w - 2, 11), ("curveto", foot_w, 12, foot_w, 17, foot_w - 1, 21),
             ("curveto", foot_w - 12, 31, foot_w - 57, 34, foot_w - 89, 34),
             ("lineto", 89, 34), ("curveto", 57, 34, 12, 31, 1, 21),
             ("curveto", 0, 17, 0, 12, 2, 11), ("close",)]
    base = shape_mask(bevel, foot)
    canvas.shadow(foot, base, 18, 19, 183)
    canvas.finish(foot, base, "#4e646a", "#15262c")
    canvas.round((foot[0] + 8, foot_y + 12, foot_w - 16, 2), 1, "#739493")
    canvas.round((x + w / 2 - 60, foot_y + 8, 120, 11), 5, "#25353a")


def deck(canvas, x, y, w, source):
    display_w = round(w * .606)
    display_h = round(display_w * source.height / source.width)
    h = display_h + 58
    frame = (x, y, w, h)
    # The squared center transitions into rounded grips at each end.
    silhouette = [
        ("moveto", 85, 3), ("lineto", w - 85, 3),
        ("curveto", w - 25, 2, w - 4, 76, w - 1, 140),
        ("lineto", w - 1, h - 143), ("curveto", w - 4, h - 40, w - 39, h - 2, w - 94, h - 2),
        ("lineto", w - 195, h - 14), ("lineto", 195, h - 14), ("lineto", 94, h - 2),
        ("curveto", 39, h - 2, 4, h - 40, 1, h - 143), ("lineto", 1, 140),
        ("curveto", 4, 76, 25, 2, 85, 3), ("close",),
    ]
    outline = shape_mask(silhouette, frame)
    canvas.shadow(frame, outline, 24, 24, 231)
    canvas.finish(frame, outline, "#5c797d", "#122227")
    shell = outline.filter(ImageFilter.MinFilter(13))
    canvas.finish(frame, shell, "#2c3b42", "#121c23")
    screen_x = x + (w - display_w) / 2
    canvas.round((screen_x - 8, y + 17, display_w + 16, display_h + 17), 13, "#070a0d", "#3a5054")
    canvas.screen((screen_x, y + 25, display_w, display_h), 4, source)

    for sx, sy in [(x + 118, y + 126), (x + w - 122, y + 185)]:
        canvas.circle(sx, sy + 3, 29, "#0b1014", "#384952")
        canvas.circle(sx, sy, 23, "#293840", "#46585d")
        canvas.circle(sx, sy - 1, 18, "#1f2c33", "#30414a")
    for sx in (x + 124, x + w - 124):
        canvas.round((sx - 35, y + 233, 70, 65), 14, "#1c2930", "#3a4b52", 2)
        canvas.round((sx - 15, y + 333, 30, 7), 3, "#516364")
    dpad_x, dpad_y = x + 56, y + 185
    canvas.round((dpad_x - 11, dpad_y - 26, 22, 52), 5, "#111c22")
    canvas.round((dpad_x - 26, dpad_y - 11, 52, 22), 5, "#111c22")
    for dx, dy in ((0, -23), (-23, 0), (23, 0), (0, 23)):
        canvas.circle(x + w - 80 + dx, y + 101 + dy, 10, "#16232b", "#4f6269")


def phone(canvas, x, y, w, source):
    display_w = w - 22
    display_h = round(display_w * source.height / source.width)
    frame = (x, y, w, display_h + 22)
    radius = 43
    mask = rounded_mask(pixels(frame[2:]), radius)
    canvas.shadow(frame, mask, 21, 21, 226)
    canvas.round((x - 3, y + 131, 7, 42), 3, "#5d7576")
    canvas.round((x - 3, y + 185, 7, 48), 3, "#526869")
    canvas.round((x + w - 3, y + 199, 7, 64), 3, "#708786")
    canvas.finish(frame, mask, "#a4b9b6", "#405659")
    canvas.round(inset(frame, 3), radius - 3, "#080c0f", "#51686d")
    canvas.screen(inset(frame, 11), radius - 11, source)
    island_w = round(w * .25)
    canvas.round((x + (w - island_w) / 2, y + 23, island_w, 18), 9, "#05080a")
    canvas.circle(x + (w + island_w) / 2 - 12, y + 32, 3, "#131f27")


def font(size, explicit):
    paths = [explicit] if explicit else [
        Path("/System/Library/Fonts/SFNS.ttf"),
        ASSETS / "branding/Inter-Medium.ttf",
        Path.home() / "Library/Fonts/Inter-Medium.ttf",
        Path("/usr/share/fonts/truetype/inter/Inter-Medium.ttf"),
        Path("/usr/share/fonts/opentype/inter/Inter-Medium.otf"),
    ]
    for path in paths:
        if path.is_file():
            selected = ImageFont.truetype(str(path), size * SCALE)
            if path.name == "SFNS.ttf":
                selected.set_variation_by_axes([100, size, 400, 490])
            return selected
    raise SystemExit("SF Pro or Inter is required. Pass --font /path/to/Inter-Medium.ttf.")


def render(sources, font_path, alternate=False):
    canvas = Canvas(alternate)
    if alternate:
        laptop(canvas, 1007, 196, 1064, sources["mac"])
        deck(canvas, 220, 715, 1020, sources["deck"])
        phone(canvas, 2022, 474, 302, sources["iphone"])
        logo_x, logo_y, logo_w = 165, 273, 452
        tagline = (165, 365, 44, "lt")
    else:
        laptop(canvas, 900, 226, 1080, sources["mac"])
        deck(canvas, 141, 713, 1036, sources["deck"])
        phone(canvas, 1950, 498, 310, sources["iphone"])
        logo_w = 416
        logo_x, logo_y = (SIZE[0] - logo_w) / 2, 69
        tagline = (SIZE[0] / 2, 151, 52, "mt")
    with Image.open(ASSETS / "branding/steam-logo.png") as emblem:
        emblem = emblem.resize(pixels((logo_w, round(logo_w * emblem.height / emblem.width))), Image.Resampling.LANCZOS)
        canvas.image.paste(emblem, pixels((logo_x, logo_y)), emblem)
    x, y, size, anchor = tagline
    canvas.draw.text(pixels((x, y)), TAGLINE, font=font(size, font_path), fill="#d5eee6", anchor=anchor)
    return canvas.image.resize(SIZE, Image.Resampling.LANCZOS)


def compact_png(image, target):
    """Fit rich cover art and smooth dark gradients in a compact PNG palette."""
    rgba = image.convert("RGBA")
    for colors, dither in ((256, .85), (256, .55), (256, .20), (256, 0), (192, 0), (128, 0)):
        indexed = imagequant.quantize_pil_image(rgba, max_colors=colors, dithering_level=dither)
        output = io.BytesIO()
        indexed.save(output, format="PNG", optimize=True)
        if output.tell() <= BYTE_LIMIT:
            target.write_bytes(output.getvalue())
            print(f"{target}: {image.width} × {image.height}, {output.tell():,} bytes")
            return
    raise SystemExit(f"Unable to fit {target} within {BYTE_LIMIT:,} bytes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_dir = ASSETS / "screenshots/showcase-sources"
    parser.add_argument("--deck", type=Path, default=source_dir / "deck-pc-library.png")
    parser.add_argument("--iphone", type=Path, default=source_dir / "ios-pc.png")
    parser.add_argument("--mac", type=Path, default=source_dir / "mac-pc.png")
    parser.add_argument("--font", type=Path)
    parser.add_argument("--output", type=Path, default=ASSETS / "screenshots/showcase.png")
    parser.add_argument("--alternate", type=Path, default=ASSETS / "screenshots/showcase-alternate.png")
    parser.add_argument("--social", type=Path, default=ASSETS / "branding/social-preview.png")
    args = parser.parse_args()

    sources = {}
    for name in ("deck", "iphone", "mac"):
        with Image.open(getattr(args, name)) as opened:
            sources[name] = opened.convert("RGB")
    primary = render(sources, args.font)
    compact_png(primary, args.output)
    compact_png(render(sources, args.font, alternate=True), args.alternate)
    # A centered 2:1 crop trims only the extra vertical margin in the backdrop.
    compact_png(ImageOps.fit(primary, (1280, 640), Image.Resampling.LANCZOS), args.social)


if __name__ == "__main__":
    main()
