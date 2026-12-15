"""What a card looks like, and where each setting comes from.

Four layers, most specific last: built-in defaults, the plugin's own settings
page, the action's settings, and the saved target's own overrides. A value that
is missing, empty or invalid in a layer is skipped, so a layer only ever says
what it means to change and Reset is "remove the key".
"""
import re
from functools import lru_cache

DEFAULTS = {"bits": False, "fahrenheit": False, "metric_icon_size": 22,
            "metric_icon_x": 0, "metric_icon_y": 0, "graph": False, "show_amount": False, "show_total": False,
            "decimal_units": False, "range_min": 0, "range_max": 0,
            "height": 22, "radius": 8, "border": 2, "inset": 3, "peak_width": 5,
            "title_size": 18, "step": 2.5, "icons": True, "volume_fill": True,
            "show_peak": True, "latch": False, "ticks": True, "side_labels": True}
LIMITS = {"icon_percent": (10, 150), "icon_dx": (-100, 100), "icon_dy": (-100, 100),
          "graph_width": (1, 8), "graph_opacity": (0, 100), "graph_samples": (2, 120),
          "metric_icon_size": (8, 32), "metric_icon_x": (-10, 60), "metric_icon_y": (-8, 60),
          "range_min": (-1e15, 1e15), "range_max": (0, 1e15),
          "height": (12, 28), "radius": (0, 20), "border": (0, 6), "inset": (0, 6),
          "peak_width": (2, 8), "title_size": (8, 22), "step": (0.001, 100)}
COLOURS = ("graph_line", "graph_fill", "colour", "background", "activity", "peak_colour",
           "left_colour", "right_colour", "handle_colour")
FLAGS = ("graph_smooth", "bits", "fahrenheit", "graph", "show_amount", "show_total", "decimal_units", "icons", "volume_fill", "show_peak", "latch", "meter", "ticks", "side_labels")
TEXT = ("name", "icon", "left_icon", "right_icon")
KEYS = tuple(DEFAULTS) + ("icon_percent", "icon_dx", "icon_dy", "graph_width", "graph_opacity", "graph_samples", "graph_smooth") + COLOURS + ("meter",) + TEXT
HEX = re.compile(r"#[0-9a-fA-F]{6}")


def clean(key, value):
    """The value in the form it is used in, or None if this layer has no say."""
    if value is None or value == "":
        return None
    if key in FLAGS:
        return value if isinstance(value, bool) else None
    if key in COLOURS:
        return value.lower() if isinstance(value, str) and HEX.fullmatch(value) else None
    if key in TEXT:
        return " ".join(value.split())[:512] if isinstance(value, str) else None
    if key in LIMITS:
        try:
            number = float(value)
        except (TypeError, ValueError):
            return None
        low, high = LIMITS[key]
        if number != number or not low <= number <= high:
            return None
        return number if key == "step" else round(number)
    return None


def effective(*layers):
    """Defaults overlaid with each layer in turn. Layers may be anything."""
    out = dict(DEFAULTS)
    for layer in layers:
        if not isinstance(layer, dict):
            continue
        for key in KEYS:
            value = clean(key, layer.get(key))
            if value is not None:
                out[key] = value
    return out


def plugin_layer(plugin):
    """The plugin page's values, the font included (as its size)."""
    saved = plugin.get_settings() if plugin is not None else {}
    if not isinstance(saved, dict):
        return {}
    layer = {k: saved[k] for k in KEYS if k in saved}
    chosen = font_choice(saved)
    if chosen and "title_size" not in layer:
        layer["title_size"] = chosen["size"]
    return layer


def font_choice(saved, key="font"):
    value = saved.get(key) if isinstance(saved, dict) else None
    if not isinstance(value, dict) or not isinstance(value.get("family"), str) or not value["family"].strip():
        return None
    size = value.get("size", DEFAULTS["title_size"])
    size = round(size) if isinstance(size, (int, float)) and size == size else DEFAULTS["title_size"]
    weight = value.get("weight", 400)
    weight = min(1000, max(100, int(weight))) if isinstance(weight, (int, float)) and weight == weight else 400
    style = value.get("style") if value.get("style") in ("normal", "italic", "oblique") else "normal"
    return {"family": value["family"].strip()[:256], "size": min(22, max(8, size)),
            "weight": weight, "style": style}


@lru_cache(maxsize=16)
def font_file(family, weight, style):
    """The file for a family the host's chooser returned, or None."""
    try:
        from matplotlib import font_manager
        return str(font_manager.findfont(font_manager.FontProperties(
            family=family, weight=weight, style=style)))
    except (ImportError, OSError, ValueError):
        return None


def plugin_font(plugin, key="font"):
    """The file for the plugin's name font, or for its "info_font" (the value line)."""
    saved = plugin.get_settings() if plugin is not None else {}
    chosen = font_choice(saved if isinstance(saved, dict) else {}, key)
    return font_file(chosen["family"], chosen["weight"], chosen["style"]) if chosen else None
