"""System tiles. History belongs to one visible binding."""
from collections import deque
from PIL import Image, ImageDraw
from . import dial


def quantity(value, unit, decimal):
    if unit == "bool":
        return "Online" if value else "Offline"
    if unit == "s":
        return f"{value//86400}d {value//3600%24}h {value//60%60}m"
    if unit in ("B", "B/s", "bit/s"):
        step = 1000 if decimal else 1024
        for prefix in ("", "K", "M", "G", "T", "P", "E"):
            if abs(value) < step or prefix == "E":
                suffix = "i" if prefix and not decimal else ""
                return f"{value:.3g} {prefix}{suffix}{unit}"
            value /= step
    scale, label = {"permille": (10, "%"), "m°C": (1000, "°C"),
                    "µW": (1e6, " W"), "milliload": (1000, ""),
                    "µJ": (1e6, " J"), "µWh": (1e6, " Wh"), "µAh": (1e6, " Ah"),
                    "µA": (1e6, " A"), "µV": (1e6, " V"), "mV": (1000, " V"),
                    "kHz": (1e6, " GHz")}.get(unit, (1, " " + unit))
    return f"{value / scale:.3g}{label}"


class Plot:
    def __init__(self):
        self.samples = deque(maxlen=120)
        self.timestamp = None

    def render(self, wide, title, sample, style, message=None, face=None, tile_size=None):
        width, height = tile_size or ((200, 100) if wide else (144, 144))
        scale = min(width / 200, height / 100) if wide else min(width, height) / 144

        def px(n):
            return max(1, round(n * scale))
        image = Image.new("RGB", (width, height), "#101720")
        draw = ImageDraw.Draw(image)
        colour = style.get("colour", "#52dfbf")
        value = sample.get("value") if sample.get("status") == "ok" else None
        maximum = sample.get("maximum")
        stamp = sample.get("timestamp")
        if message:
            self.samples.clear()
            self.timestamp = None
        elif stamp != self.timestamp or not self.samples:
            self.samples.append(value)
            self.timestamp = stamp
        label = message or ("Warming up" if sample.get("status") == "warming" else "Unavailable")
        if value is not None and not message:
            unit = sample["unit"]
            decimal = style["decimal_units"]
            label = quantity(value, unit, decimal)
            if unit == "m°C" and style["fahrenheit"]:
                label = f"{value * .0018 + 32:.1f}°F"
            if unit == "B/s" and style["bits"]:
                label = quantity(value * 8, "bit/s", True)
            if unit == "B" and maximum:
                if style["show_total"]:
                    label += " / " + quantity(maximum, unit, decimal)
                elif not style["show_amount"]:
                    label = f"{100 * value / maximum:.1f}%"
        icon = dial.custom_icon(style["icon"]) if style["icons"] and style.get("icon") else None
        left = px(10)
        value_left = 0
        if icon and not wide and "icon_percent" in style:
            # Status saved offsets as percentages from the centre of the tile.
            icon = icon.copy()
            size = round(min(width, height) * style["icon_percent"] / 100 * style["metric_icon_size"] / 22)
            icon.thumbnail((size, size))
            x = round((width-icon.width)/2 + width * style.get("icon_dx", 0)/100 + style["metric_icon_x"]*scale)
            y = round((height-icon.height)/2 + height * style.get("icon_dy", 0)/100 + style["metric_icon_y"]*scale)
            image.paste(icon, (x, y), icon)
            value_left = min(width//2, max(0, x+icon.width))
        elif icon:
            icon = icon.copy()
            size = px(style["metric_icon_size"])
            icon.thumbnail((size, size))
            x = round((9 + style["metric_icon_x"]) * scale)
            y = round((18 + style["metric_icon_y"]) * scale)
            image.paste(icon, (x, y - icon.height//2), icon)
            left = x + icon.width + px(5)
        if not wide and label == "Choose target":
            label = "Choose"
        title_size = px(style["title_size"])
        while not wide and title_size > max(8, px(12)) and dial.font(title_size, path=face).getlength(title) > width-left-px(8):
            title_size -= 1
        dial.label(draw, (left, px(18)), title, title_size, width-left-px(8), path=face)
        size = px(22 if wide else 25)
        while size > max(8, px(10)) and dial.font(size).getlength(label) > width-value_left-px(12):
            size -= 1
        value_y = height//2 if value_left else px(46 if wide else 61)
        dial.label(draw, ((width+value_left)//2, value_y), label, size, width-value_left-px(8),
                   colour if value is not None else "#a3b2c5", centre=True)
        bottom = height - px(10)
        top = px(63 if wide else (104 if value_left else 86)) if style["graph"] else bottom - px(style["height"])
        edge = px(9)
        draw.rounded_rectangle((edge, top, width-edge, bottom), px(5), style.get("background", dial.TRACK))
        samples = list(self.samples)[-style.get("graph_samples", 60):]
        typical = {"m°C": 100000, "rpm": 3000, "milliload": 1000}.get(sample.get("unit"), 1)
        high = style["range_max"] or maximum or max([typical] + [x for x in samples if x is not None])
        low = style["range_min"]
        if low >= high:
            low = 0

        def ratio(point):
            return max(0, min(1, (point-low)/(high-low)))

        if style["graph"]:
            ink = ImageDraw.Draw(image, "RGBA")
            line = style.get("graph_line", colour)
            fill = style.get("graph_fill", line)
            alpha = round(255 * style.get("graph_opacity", 0) / 100)
            stroke = px(style.get("graph_width", 2))
            count = style.get("graph_samples", 60)
            pad = px(11)
            def segment(points):
                if len(points) == 1:
                    x, y = points[0]
                    ink.ellipse((x-1, y-1, x+1, y+1), line)
                elif points:
                    if alpha:
                        ink.polygon([(points[0][0], bottom), *points, (points[-1][0], bottom)],
                                    fill + f"{alpha:02x}")
                    ink.line(points, line, stroke)

            points = []
            for i, point in enumerate(samples, count-len(samples)):
                if point is None:
                    segment(points)
                    points = []
                    continue
                x = pad + round(i*(width-2*pad)/(count-1))
                y = bottom-px(2)-round(ratio(point)*(bottom-top-2*px(2)))
                if points and style.get("graph_smooth"):
                    x0, y0 = points[-1]
                    for column in range(x0+1, x):
                        t = (column-x0)/(x-x0)
                        points.append((column, round(y0+(y-y0)*t*t*(3-2*t))))
                points.append((x, y))
            segment(points)
        elif value is not None and not message:
            length = round((width-2*edge)*ratio(value))
            if length:
                draw.rounded_rectangle((edge, top, edge+length, bottom), min(px(5), length//2), colour)
        return image
