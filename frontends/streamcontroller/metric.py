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
        self.samples = deque(maxlen=60)
        self.timestamp = None

    def render(self, wide, title, sample, style, message=None, face=None):
        width, height = (200, 100) if wide else (144, 144)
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
        left = 10
        if icon:
            icon = icon.copy()
            size = style["metric_icon_size"]
            icon.thumbnail((size, size))
            x = 9 + style["metric_icon_x"]
            image.paste(icon, (x, 18 - icon.height//2 + style["metric_icon_y"]), icon)
            left = x + icon.width + 5
        dial.label(draw, (left, 18), title, style["title_size"], width-left-8, path=face)
        size = 22 if wide else 25
        while size > 10 and dial.font(size).getlength(label) > width-16:
            size -= 1
        dial.label(draw, (width//2, 46 if wide else 61), label, size, width-12,
                   colour if value is not None else "#a3b2c5", centre=True)
        bottom = height - 10
        top = (63 if wide else 86) if style["graph"] else bottom - style["height"]
        draw.rounded_rectangle((9, top, width-9, bottom), 5, style.get("background", dial.TRACK))
        typical = {"m°C": 100000, "rpm": 3000, "milliload": 1000}.get(sample.get("unit"), 1)
        high = style["range_max"] or maximum or max([typical] + [x for x in self.samples if x is not None])
        low = style["range_min"]
        if low >= high:
            low = 0

        def ratio(point):
            return max(0, min(1, (point-low)/(high-low)))

        if style["graph"]:
            previous = None
            for i, point in enumerate(self.samples, 60-len(self.samples)):
                if point is None:
                    previous = None
                    continue
                x = 11 + round(i*(width-22)/59)
                y = bottom-2-round(ratio(point)*(bottom-top-4))
                if previous:
                    draw.line((*previous, x, y), colour, 2)
                else:
                    draw.ellipse((x-1, y-1, x+1, y+1), colour)
                previous = x, y
        elif value is not None and not message:
            length = round((width-18)*ratio(value))
            if length:
                draw.rounded_rectangle((9, top, 9+length, bottom), min(5, length//2), colour)
        return image
