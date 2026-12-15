"""Stream Deck Plus LCD regions. The 25 Hz path only copies pixels and paints levels."""
from functools import lru_cache
from PIL import Image, ImageColor, ImageDraw, ImageFont

WIDTH = 184
ACCENT = {"inputs": "#53e2cd", "outputs": "#64bcff", "monitor": "#ffb855",
          "balance": "#c0a1ff", "bus": "#ffb855"}
WHITE = "#f5f8ff"
MUTED = "#ff767f"
TRACK = "#25303e"


@lru_cache(maxsize=32)
def font(size, bold=True, path=None):
    """The chosen font file if there is one, else the built-in faces."""
    weight = "Bold" if bold else "Medium"
    for name in ((path,) if path else ()) + (f"/usr/share/fonts/noto/NotoSans-{weight}.ttf",
                 "DejaVuSans-Bold.ttf" if bold else "DejaVuSans.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default(size=size)


def label(draw, xy, text, size, width, colour=WHITE, bold=True, path=None, centre=False):
    face = font(size, bold, path)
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
    draw.text(xy, text, anchor="mm" if centre else "lm", font=face, fill=colour)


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


@lru_cache(maxsize=32)
def custom_icon(path):
    try:
        with Image.open(path, formats=("PNG", "JPEG", "WEBP")) as src:
            if src.width * src.height > 16000000:
                return None
            src.thumbnail((48, 48), Image.Resampling.LANCZOS)
            return src.convert("RGBA")
    except (OSError, ValueError, Image.DecompressionBombError):
        return None


def header(kind, title, detail, level, muted, playing, colour, icon, pixels, message, ready, icons=True, size=18, height=22, volume=True, radius=8, border=2, inset=3, peak_width=5, background="", activity="", peak_colour="", font_path=None, left_colour="", right_colour="", handle_colour="", ticks=True, side_labels=True, left_icon="", right_icon="", info_path=None):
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
    split = kind == "balance"       # side marks above the bar, no main icon
    start = 61 if icons and not split else 8
    art_icon = custom_icon(icon) if icons and icon and icon.startswith("/") and not split else None
    if split:
        pass
    elif art_icon:
        image.paste(art_icon, (30-art_icon.width//2, 34-art_icon.height//2), art_icon)
    elif icons and pixels and media and not icon:
        art = Image.frombytes("RGBA", (64, 64), pixels).resize((48, 48), Image.Resampling.LANCZOS)
        mask = rounded(48, 48, 7)
        image.paste(art, (6, 10), mask)
    elif icons and icon:
        label(draw, (8, 34), icon, 27, 46, tint)
    elif icons:
        glyph = badge(kind, tint, muted, playing)
        image.paste(glyph, (6, 11), glyph)
    width = 193 - start
    if split:
        width = 184
    if font(size, True, font_path).getlength(title[:96]) > width:
        size = max(14, size - 3)
    label(draw, (100 if split else start, 19 if not split else 15), title, size, width,
          path=font_path, centre=split)
    if message or not ready:
        value = message or "Unavailable"
    elif kind == "balance":
        offset = (track - 500) / 5
        value = "Centred" if not offset else f"{abs(offset):g}% {'right' if offset > 0 else 'left'}"
    elif media:
        value = detail or ("Playing" if playing else "Paused")
    else:
        value = "Muted" if muted else f"{track/10:g}%" if level is not None else detail
    label(draw, (100 if split else start, 49 if split else 47), value, 21 if len(value) <= 7 else 15,
          104 if split else width, tint, path=info_path or font_path, centre=split)
    y = 92 - height
    border = min(border, (height-6)//2)
    h = height - 2*border
    w = WIDTH - 2*border
    x = 8 + border
    y += border
    dim = rgb(background, tuple(round(c*.28) for c in tint))
    image.paste(dim, (8, y-border, 192, 92), rounded(WIDTH, height, radius))
    length = round(w * track / 1000) if volume or media else w
    if kind == "balance":
        balance_bar(image, draw, (x, y, w, h), track, tint, ticks, side_labels,
                    rgb(left_colour, tint), rgb(right_colour, tint), rgb(handle_colour, (245, 248, 255)),
                    None, None)
        # Just above the bar, close enough to read as that end's label.
        size, top = 28, y - border - 3 - 28
        for art, text, cell in ((side_icon(left_icon, size), "L", 8), (side_icon(right_icon, size), "R", 164)):
            if art:
                image.paste(art, (cell + (size - art.width) // 2, top + (size - art.height) // 2), art)
            elif side_labels:
                draw.text((cell + size / 2, top + size / 2), text, font=font(22, True),
                          anchor="mm", fill=(176, 188, 204))
    elif length and (volume or media):
        image.paste(tint, (x,y,x+length,y+h), rounded(length,h,max(0,radius-border)))
    inset = min(inset, (h-4)//2)
    bright = rgb(activity, tuple(round(c+(255-c)*.72) for c in tint))
    meter = None if muted or not ready or media or kind == "balance" else (
        x+inset, y+inset, length-2*inset, h-2*inset, bright, rgb(peak_colour, WHITE), peak_width)
    return image, meter


def side_icon(path, height):
    """A picture for one end of the balance bar, or None to use a letter."""
    art = custom_icon(path) if path and path.startswith("/") else None
    if art:
        art.thumbnail((height, height), Image.Resampling.LANCZOS)
    return art


def balance_bar(image, draw, box, track, tint, ticks, side_labels, left, right, grip,
                left_art=None, right_art=None):
    """The balance track: a slim rounded track with the side marks at its ends,
    a fill from the centre to the handle in the colour of the side it leans to,
    and a tall, narrow handle with fully rounded ends standing across the track."""
    x, y, w, h = box
    end = 6
    handle_w = max(8, round(h * .5))
    inner = w - 2 * end
    centre = x + w / 2
    at = x + end + handle_w / 2 + (inner - handle_w) * track / 1000
    slim = max(4, h // 4)
    top = y + (h - slim) // 2
    pill(image, x + end - 4, top, inner + 8, slim, tuple(round(c * .45) for c in tint))
    if ticks:
        faint = tuple(round(c * .8) for c in tint)
        for i in range(1, 8):
            tick = round(x + end + handle_w / 2 + (inner - handle_w) * i / 8)
            size = 3 if i != 4 else 5
            draw.line((tick, y + h // 2 - slim // 2 - size, tick, y + h // 2 - slim // 2 - 1), fill=faint)
            draw.line((tick, y + h // 2 + slim // 2 + 1, tick, y + h // 2 + slim // 2 + size), fill=faint)
    lean = left if at < centre else right
    pill(image, round(min(at, centre)), top, round(abs(at - centre)), slim, lean)
    pill(image, round(at - handle_w / 2), y - 1, handle_w, h + 2, grip)


def rgb(value, fallback):
    try:
        return ImageColor.getrgb(value)[:3]
    except (ValueError, TypeError):
        return fallback


@lru_cache(maxsize=768)
def rounded(w, h, radius):
    mask = Image.new("L", (w*4, h*4))
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, w*4-1, h*4-1),
                                           min(radius*4, w*2, h*2), fill=255)
    return mask.resize((w,h), Image.Resampling.LANCZOS)


def pill(image, x, y, w, h, colour):
    if w > 0:
        image.paste(colour, (x,y,x+w,y+h), rounded(w,h,h))


def paint(base, bar):
    image, meter = base
    image = image.copy()
    if bar and meter:
        width, rms, peak, clip = bar
        x, y, w, h, bright, marker, thickness = meter
        if width and w > 0:
            pill(image, x, y, min(w, round(w*rms/width)), h, bright)
            edge = min(w, round(w*peak/width))
            if edge:
                size = min(thickness, edge)
                pill(image, x+edge-size, y, size, h, marker)
        if clip:
            pill(image, 187, y, 3, h, "#ff4657")
    return image
