"""Stream Deck Plus LCD regions. The 25 Hz path only copies pixels and paints levels."""
from functools import lru_cache
from PIL import Image, ImageColor, ImageDraw, ImageFont

WIDTH = 184
ACCENT = {"inputs": "#53e2cd", "outputs": "#64bcff", "monitor": "#ffb855",
          "balance": "#c0a1ff", "bus": "#ffb855"}
KINDS = {"inputs": "INPUT", "outputs": "OUTPUT", "monitor": "MONITOR",
         "balance": "BALANCE", "bus": "SHARED BUS", "last-player": "LAST PLAYING"}
WHITE = "#f5f8ff"
MUTED = "#ff767f"
TRACK = "#25303e"


@lru_cache(maxsize=16)
def font(size, bold=True):
    weight = "Bold" if bold else "Medium"
    for name in (f"/usr/share/fonts/noto/NotoSans-{weight}.ttf",
                 "DejaVuSans-Bold.ttf" if bold else "DejaVuSans.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default(size=size)


def label(draw, xy, text, size, width, colour=WHITE, bold=True):
    face = font(size, bold)
    text = " ".join(text.split())[:96]
    if face.getlength(text) > width:
        lo, hi = 0, len(text)
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if face.getlength(text[:mid] + "…") <= width:
                lo = mid
            else:
                hi = mid - 1
        text = text[:lo] + "…"
    draw.text(xy, text, anchor="lm", font=face, fill=colour)


@lru_cache(maxsize=64)
def badge(kind, colour, level, muted, playing):
    # Supersample the static vector work once per setting.
    image = Image.new("RGBA", (240, 240))
    pen = ImageDraw.Draw(image)
    pen.arc((10, 10, 230, 230), 130, 410, fill=TRACK, width=14)
    if level:
        pen.arc((10, 10, 230, 230), 130, 130 + level * .28, fill=colour, width=14)
    if kind == "inputs":
        pen.rounded_rectangle((98, 55, 142, 131), 22, fill=colour)
        pen.arc((80, 75, 160, 153), 0, 180, fill=colour, width=10)
        pen.line((120, 151, 120, 177), fill=colour, width=10)
        pen.line((97, 177, 143, 177), fill=colour, width=10)
    elif kind in ("outputs", "monitor", "bus"):
        pen.polygon([(59, 98), (82, 98), (119, 66), (119, 167), (82, 135), (59, 135)], fill=colour)
        for r in (42, 64):
            pen.arc((114-r, 116-r, 114+r, 116+r), -47, 47, fill=colour, width=10)
    elif kind == "balance":
        for x, y in ((78, 97), (120, 141), (162, 81)):
            pen.line((x, 63, x, 171), fill=colour, width=8)
            pen.ellipse((x-14, y-14, x+14, y+14), fill=colour)
    elif playing:
        for x in (82, 131):
            pen.rounded_rectangle((x, 70, x+26, 163), 6, fill=colour)
    else:
        pen.polygon([(91, 63), (91, 171), (173, 117)], fill=colour)
    if muted:
        pen.line((57, 58, 181, 177), fill="black", width=24)
        pen.line((57, 58, 181, 177), fill=MUTED, width=12)
    return image.resize((60, 60), Image.Resampling.LANCZOS)


def header(kind, title, detail, level, muted, playing, colour, icon, pixels, message, ready):
    """Render once per card change. Artwork and names stay local to this action."""
    image = Image.new("RGB", (200, 100), "#070b11")
    draw = ImageDraw.Draw(image)
    try:
        tint = ImageColor.getrgb(colour or ACCENT.get(kind, "#83ed9c"))[:3]
    except (ValueError, TypeError):
        tint = ImageColor.getrgb(ACCENT.get(kind, "#83ed9c"))
    if muted or not ready:
        tint = ImageColor.getrgb(MUTED)
    track = level if ready and level is not None else 0
    media = kind in ("players", "last-player")
    if pixels and media and not icon:
        art = Image.frombytes("RGBA", (64, 64), pixels)
        mask = Image.new("L", art.size)
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, 63, 63), 9, fill=255)
        image.paste(art, (6, 5), mask)
    elif icon:
        label(draw, (8, 36), icon, 28, 59, tint)
    else:
        glyph = badge(kind, tint, track, muted, playing)
        image.paste(glyph, (6, 7), glyph)
    status = KINDS.get(kind, "PLAYING" if playing else "PAUSED")
    label(draw, (75, 12), status, 11, 121, tint)
    label(draw, (74, 34), title, 18 if len(title) < 12 else 15, 122)
    if message or not ready:
        value = message or "Unavailable"
    elif kind == "balance":
        offset = (track - 500) / 5
        value = "Centre" if not offset else f"{'R' if offset > 0 else 'L'}  {abs(offset):g}%"
    elif media:
        value = detail or ("Playing" if playing else "Paused")
    else:
        value = "Muted" if muted else f"{track/10:g}%" if level is not None else detail
    label(draw, (74, 57), value, 22 if len(value) <= 7 else 14, 121, tint if muted else WHITE)
    draw.rounded_rectangle((8, 77, 191, 92), 7, fill=TRACK)
    if kind == "balance":
        x = 16 + round(track * .167)
        draw.rounded_rectangle((min(x, 99), 77, max(x, 100), 92), 1, fill=tint)
        draw.line((100, 74, 100, 95), fill=WHITE, width=2)
        draw.ellipse((x-7, 77, x+7, 92), fill=WHITE)
        for i in range(1, 8):
            x = 16 + round(i * 167 / 8)
            if i != 4:
                draw.line((x, 82, x, 87), fill="#738298")
    elif track:
        width = round(WIDTH * track / 1000)
        fill = tint if media or muted else tuple(round(c * .52) for c in tint)
        if width:
            draw.rounded_rectangle((8, 77, 7+width, 92), min(7, width//2), fill=fill)
            draw.line((7+width, 79, 7+width, 90), fill=tint, width=2)
    return image, tint


def paint(base, bar):
    image, tint = base
    image = image.copy()
    if bar:
        _, rms, peak, clip = bar
        draw = ImageDraw.Draw(image)
        if rms:
            draw.rounded_rectangle((8, 80, 7+rms, 89), min(4, rms//2), fill=tint)
        if peak:
            draw.line((7+peak, 78, 7+peak, 91), fill=WHITE, width=2)
        if clip:
            draw.ellipse((181, 6, 191, 16), fill="#ff4052")
    return image
