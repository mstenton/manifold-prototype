"""Stream Deck Plus LCD regions. The 25 Hz path only copies pixels and paints levels."""
from functools import lru_cache
from PIL import Image, ImageColor, ImageDraw, ImageFont

WIDTH = 184
ACCENT = {"inputs": "#53e2cd", "outputs": "#64bcff", "monitor": "#ffb855",
          "balance": "#c0a1ff", "bus": "#ffb855"}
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
def badge(kind, colour, muted, playing):
    # Supersample the static vector work once per setting.
    image = Image.new("RGBA", (240, 240))
    pen = ImageDraw.Draw(image)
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
    return image.crop((40, 40, 200, 200)).resize((46, 46), Image.Resampling.LANCZOS)


def header(kind, title, detail, level, muted, playing, colour, icon, pixels, message, ready, icons=True, size=18, height=18, volume=True):
    """Render once per card change. Artwork and names stay local to this action."""
    image = Image.new("RGB", (200, 100), "black")
    draw = ImageDraw.Draw(image)
    try:
        tint = ImageColor.getrgb(colour or ACCENT.get(kind, "#83ed9c"))[:3]
    except (ValueError, TypeError):
        tint = ImageColor.getrgb(ACCENT.get(kind, "#83ed9c"))
    if muted or not ready:
        tint = ImageColor.getrgb(MUTED)
    track = level if ready and level is not None else 0
    media = kind in ("players", "last-player")
    start = 61 if icons else 8
    if icons and pixels and media and not icon:
        art = Image.frombytes("RGBA", (64, 64), pixels).resize((48, 48), Image.Resampling.LANCZOS)
        mask = Image.new("L", art.size)
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, 47, 47), 6, fill=255)
        image.paste(art, (6, 10), mask)
    elif icons and icon:
        label(draw, (8, 34), icon, 27, 46, tint)
    elif icons:
        glyph = badge(kind, tint, muted, playing)
        image.paste(glyph, (6, 11), glyph)
    width = 193 - start
    if font(size).getlength(title[:96]) > width:
        size = max(14, size - 3)
    label(draw, (start, 19), title, size, width)
    if message or not ready:
        value = message or "Unavailable"
    elif kind == "balance":
        offset = (track - 500) / 5
        value = "Centre" if not offset else f"{'R' if offset > 0 else 'L'}  {abs(offset):g}%"
    elif media:
        value = detail or ("Playing" if playing else "Paused")
    else:
        value = "Muted" if muted else f"{track/10:g}%" if level is not None else detail
    label(draw, (start, 47), value, 23 if len(value) <= 7 else 15, width, tint)
    y = 92 - height
    radius = min(5, height // 2)
    if kind == "balance":
        y, height = 77, 16
    draw.rounded_rectangle((8, y, 191, y+height-1), radius, fill=TRACK)
    if kind == "balance":
        x = 16 + round(track * .167)
        draw.rounded_rectangle((min(x, 99), 77, max(x, 100), 92), 1, fill=tint)
        draw.line((100, 74, 100, 95), fill=WHITE, width=2)
        handle = x
        for i in range(1, 8):
            x = 16 + round(i * 167 / 8)
            if i != 4:
                draw.line((x, 82, x, 87), fill="#738298")
        draw.ellipse((handle-7, 77, handle+7, 92), fill=WHITE)
    elif track and (volume or media):
        width = min(WIDTH, round(WIDTH * track / 1000))
        fill = tint if media or muted else tuple(round(c * .47) for c in tint)
        if width:
            draw.rounded_rectangle((8, y, 7+width, 91), min(radius, width//2), fill=fill)
    return image, tint, height


@lru_cache(maxsize=32)
def spectrum(tint, height):
    strip = Image.new("RGB", (WIDTH, height))
    pen = ImageDraw.Draw(strip)
    for x in range(WIDTH):
        mix = x / WIDTH
        pen.line((x, 0, x, height-1), fill=tuple(round(c + (255-c)*mix*.45) for c in tint))
    return strip


def paint(base, bar):
    image, tint, height = base
    image = image.copy()
    if bar:
        width, rms, peak, clip = bar
        draw = ImageDraw.Draw(image)
        top = 95 - height
        if rms > 4:
            image.paste(spectrum(tint, height).crop((0, 0, rms-4, height-6)), (10, top))
        if peak > 4:
            x = 5 + min(width, peak)
            draw.line((x, top, x, 88), fill=WHITE, width=2)
        if clip:
            draw.rectangle((187, top, 189, 88), fill="#ff4657")
    return image
