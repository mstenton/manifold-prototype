"""Settings pages: one layout for every action, and the plugin's own page.

Every action gets the same five sections in the same order, built here from
its domain's table row and never by the action itself:

    Target        what it controls, in cycle order
    Name and icon how it is labelled
    Controls      dial step
    Display       what the tile shows
    Colours       the bar colours

Between Target and the rest sits one "Customise" row. Everything below it edits
either the whole action or one saved target; the rows show the value that
applies there and Reset removes only that layer's override (prefs.py).
"""
from PIL import ImageColor
from gi.repository import Adw, Gtk
from . import dial, prefs, ui
from .client import Refused
from .domains import DOMAINS, EVENTS

MAX_TARGETS = 16
ALL = "All targets in this action"


def shade(hex_colour, amount):
    """Toward black for amount < 0, toward white for amount > 0."""
    rgb = ImageColor.getrgb(hex_colour)[:3]
    if amount < 0:
        rgb = tuple(round(c * (1 + amount)) for c in rgb)
    else:
        rgb = tuple(round(c + (255 - c) * amount) for c in rgb)
    return "#%02x%02x%02x" % rgb


def fallback(domain, key, base):
    """What 'automatic' looks like for a colour, so the button shows it."""
    accent = base or dial.ACCENT.get(domain, "#83ed9c")
    return {"colour": accent, "background": shade(accent, -.72),
            "activity": shade(accent, .72), "peak_colour": dial.WHITE,
            "left_colour": accent, "right_colour": accent,
            "handle_colour": "#f5f8ff"}[key]


class Binder:
    """The fields of one layer, kept in step with the value that applies."""

    def __init__(self):
        self.fields = []

    def add(self, key, field):
        self.fields.append((key, field))
        return field

    def refresh(self):
        for key, field in self.fields:
            own = self.own(key)
            field.show(self.shown(key), own is not None)

    def edit(self, key):
        """Callbacks for a field: (changed, reset)."""
        return (lambda value: self.write(key, value)), (lambda: self.write(key, None))

    def clear(self, keys):
        for key in keys:
            self.write(key, None, refresh=False)
        self.refresh()


class PluginScope(Binder):
    """The plugin page: defaults every action starts from."""

    def __init__(self, plugin):
        super().__init__()
        self.plugin = plugin

    def own(self, key):
        return prefs.clean(key, self.plugin.get_settings().get(key))

    def shown(self, key):
        value = prefs.effective(prefs.plugin_layer(self.plugin)).get(key)
        if key in prefs.COLOURS:
            return value or fallback("outputs", key, None)
        return value

    def write(self, key, value, refresh=True):
        settings = dict(self.plugin.get_settings())
        if value is None:
            settings.pop(key, None)
        else:
            settings[key] = value
        self.plugin.set_settings(settings)
        self.plugin.restyle()
        if refresh:
            self.refresh()


def name_of(target, position, known=()):
    """What to call a saved target: the person's own name for it, else the
    daemon's name (saved, or looked up from what discovery found), else its
    position. Targets saved by older versions carry no name at all."""
    named = (target.get("appearance", {}).get("name") or target.get("label")
             or target.get("name"))
    if named:
        return named
    found = next((n for n, selector in known if selector == target.get("selector")), None)
    return found or f"Target {position + 1}"


def heal(action, known):
    """Write the daemon's names into saved targets that have none, so they keep
    a real name when nothing is running."""
    settings = action.get_settings()
    changed = False
    for target in settings.get("targets", []):
        if not target.get("label"):
            found = next((n for n, selector in known if selector == target.get("selector")), None)
            if found:
                target["label"], changed = found, True
    if changed:
        action.set_settings(settings)


class ActionScope(Binder):
    """An action's page: the whole action, or one of its saved targets."""

    def __init__(self, action):
        super().__init__()
        self.action = action
        self.target = None          # a saved target's selector, or None for all
        self.selectors = []
        self.row = ui.choice("Customise", "Name, step, display and colours below apply to this")
        self.row.connect("notify::selected", self.chosen)
        self.building = False
        self.rebuild()

    def saved(self):
        return list(self.action.get_settings().get("targets", []))

    def rebuild(self):
        """After the saved targets change."""
        saved = self.saved()
        self.selectors = [t["selector"] for t in saved]
        if self.target not in self.selectors:
            self.target = None
        known = getattr(self.action, "known", ())
        names = [ALL] + [name_of(t, i, known) for i, t in enumerate(saved)]
        self.building = True
        ui.model(self.row, names,
                 self.selectors.index(self.target) + 1 if self.target in self.selectors else 0)
        self.building = False
        self.refresh()

    def chosen(self, *_):
        if self.building:
            return
        index = self.row.get_selected()
        self.target = self.selectors[index - 1] if 0 < index <= len(self.selectors) else None
        self.refresh()

    def item(self, settings):
        return next((t for t in settings.get("targets", []) if t["selector"] == self.target), None)

    def layer(self, settings):
        if self.target is None:
            return settings
        found = self.item(settings)
        return found.get("appearance", {}) if found else {}

    def own(self, key):
        settings = self.action.get_settings()
        value = self.layer(settings).get(key)
        if value is None and key == "meter" and self.target is not None:
            # Saved by an earlier version on the target itself.
            value = (self.item(settings) or {}).get("meter")
        return prefs.clean(key, value)

    def stack(self):
        settings = self.action.get_settings()
        found = self.item(settings) if self.target is not None else None
        layers = [prefs.plugin_layer(self.action.plugin_base), settings]
        if found:
            layers += [{"meter": found.get("meter")}, found.get("appearance", {})]
        return prefs.effective(*layers)

    def shown(self, key):
        value = self.stack().get(key)
        if key in prefs.COLOURS:
            return value or fallback(self.action.domain, key, self.stack().get("colour"))
        if key == "meter" and value is None:
            return self.action.meter_default()
        return value

    def write(self, key, value, refresh=True):
        settings = self.action.get_settings()
        if self.target is None:
            layer = settings
        else:
            found = self.item(settings)
            if found is None:
                return
            layer = found.setdefault("appearance", {})
            if key == "meter":
                found.pop("meter", None)
        if value is None:
            layer.pop(key, None)
        else:
            layer[key] = value
        self.action.set_settings(settings)
        self.action.restyle()
        if refresh:
            self.refresh()


class Targets:
    """The saved targets: pick, add, order, remove. Discovery runs by itself."""

    def __init__(self, action, scope):
        self.action, self.scope = action, scope
        self.domain = DOMAINS[action.domain]
        self.found = []
        self.editing = False
        self.on_change = []     # called after every sync, by rows that follow the active target
        self.active = ui.choice("Active target", "Touch the dial to cycle", enable_search=True)
        self.active.connect("notify::selected", self.select)
        self.order = Adw.ActionRow(title="Order")
        self.up = ui.icon_button("go-up-symbolic", "Move earlier", lambda: self.move(-1))
        self.down = ui.icon_button("go-down-symbolic", "Move later", lambda: self.move(1))
        self.remove = ui.icon_button("user-trash-symbolic", "Remove this target", self.drop)
        for widget in (self.up, self.down, self.remove):
            self.order.add_suffix(widget)
        self.pick = ui.choice(f"Add {self.domain.noun}", "", enable_search=True)
        self.pick.connect("notify::selected", self.chose)
        self.refresh_button = ui.button("Refresh", lambda: self.search(True))
        self.add_button = ui.button("Add", self.add)
        self.pick.add_suffix(self.refresh_button)
        self.pick.add_suffix(self.add_button)
        self.rows = [self.active, self.order, self.pick]
        if self.domain.key == "metrics":
            self.group = self.device = ""
            self.categories = ui.choice("Category")
            self.devices = ui.choice("Device")
            self.categories.connect("notify::selected", self.filter_metrics, False)
            self.devices.connect("notify::selected", self.filter_metrics, True)
            self.rows[2:2] = [self.categories, self.devices]
        if self.domain.key == "balance":
            self.rows += self.pairing()
        self.action.on_card = self.pair_detail
        self.sync()
        self.search()

    def saved(self):
        return list(self.action.get_settings().get("targets", []))

    def index(self):
        saved = self.saved()
        return self.action.get_settings().get("index", 0) % len(saved) if saved else 0

    def names(self):
        known = getattr(self.action, "known", ())
        # Only say a target is missing when discovery actually returned something.
        def missing(target):
            return bool(known) and all(sel != target.get("selector") for _, sel in known)
        return [name_of(t, i, known) + (" · not found" if missing(t) else "")
                for i, t in enumerate(self.saved())]

    def filter_metrics(self, row, _, device):
        if self.editing:
            return
        index = row.get_selected()
        names = self.device_names if device else self.group_names
        if index >= len(names):
            return
        if device:
            self.device = names[index]
        else:
            self.group, self.device = names[index], ""
        self.sync()

    def filtered(self, free):
        groups = getattr(self.action.bridge, "metric_groups", {})

        def metadata(pair):
            return groups.get(pair[1].get("key"), ("", ""))

        self.group_names = [""] + sorted({metadata(p)[0] for p in self.found} - {""})
        if self.group not in self.group_names:
            self.group = ""
        ui.model(self.categories, ["All categories"] + self.group_names[1:], self.group_names.index(self.group))
        matching = [p for p in self.found if not self.group or metadata(p)[0] == self.group]
        self.device_names = [""] + sorted({metadata(p)[1] for p in matching} - {""})
        if self.device not in self.device_names or len(self.device_names) <= 2:
            self.device = ""
        ui.model(self.devices, ["All devices"] + self.device_names[1:], self.device_names.index(self.device))
        self.devices.set_visible(len(self.device_names) > 2)
        return [p for p in free if (not self.group or metadata(p)[0] == self.group)
                and (not self.device or metadata(p)[1] == self.device)]

    def commit(self, targets, index):
        settings = self.action.get_settings()
        settings.update(targets=targets, index=index)
        self.action.set_settings(settings)
        self.action.sync()
        self.action.restyle()
        self.scope.rebuild()
        self.sync()

    def sync(self):
        """Bring every row in line with what is saved and what was found."""
        saved, index = self.saved(), self.index()
        taken = [t["selector"] for t in saved]
        free = [(name, sel) for name, sel in self.found if sel not in taken]
        self.editing = True
        if self.domain.key == "metrics":
            free = self.filtered(free)
        self.available = free
        ui.model(self.active, self.names() or ["Nothing added yet"], index)
        ui.model(self.pick, ["Choose…"] + [name for name, _ in free])
        self.editing = False
        self.order.set_subtitle(" → ".join(self.names()) or "Add a target to begin")
        self.pair_detail(getattr(self.action, "current", None) or {})
        self.active.set_sensitive(len(saved) > 0)
        self.up.set_sensitive(index > 0)
        self.down.set_sensitive(index < len(saved) - 1)
        self.remove.set_sensitive(len(saved) > 0)
        self.chose()
        for callback in self.on_change:
            callback()

    def pairing(self):
        """Make a new pair from two outputs, or forget one. The daemon declares it
        and captures both levels; nothing is written to the devices."""
        self.left = ui.choice("Left output", "The first of the two")
        self.right = ui.choice("Right output", "The second of the two")
        self.make = ui.button("Create pair", self.create)
        row = Adw.ActionRow(title="Create pair", subtitle="Saves both current levels as the starting point")
        row.add_suffix(self.make)
        self.created = row
        self.outputs = []
        self.armed = None
        self.forget_row = Adw.ActionRow(title="Forget active pair",
                                        subtitle="Removes it and its saved levels. Sound is not changed")
        self.forget_button = ui.button("Forget", self.forget)
        self.forget_row.add_suffix(self.forget_button)
        try:
            self.action.bridge.titles("pairing", self.loaded)
        except Refused:
            row.set_subtitle("Busy. Reopen this page in a moment")
        return [ui.section("New pair", "Pick two outputs to balance",
                           [self.left, self.right, row]), self.forget_row]

    def loaded(self, titles):
        self.outputs = list(titles)
        ui.model(self.left, self.outputs or ["Nothing found"], 0)
        ui.model(self.right, self.outputs or ["Nothing found"], min(1, len(self.outputs) - 1))
        self.make.set_sensitive(len(self.outputs) > 1)

    def create(self):
        if len(self.outputs) < 2:
            return
        left, right = (self.outputs[self.left.get_selected()],
                       self.outputs[self.right.get_selected()])
        if left == right:
            self.created.set_subtitle("Choose two different outputs")
            return
        self.make.set_sensitive(False)
        self.created.set_subtitle("Creating…")

        def done(ok, text):
            self.make.set_sensitive(True)
            if not ok:
                self.created.set_subtitle(text)
                return
            self.created.set_subtitle("Created " + text)
            self.search(True, then=lambda: self.add_named(text))
        try:
            self.action.bridge.pair(left, right, done)
        except Refused:
            self.make.set_sensitive(True)
            self.created.set_subtitle("Busy. Try again")

    def add_named(self, name):
        """Make the pair just created the active target."""
        for position, (found, selector) in enumerate(self.available):
            if found == name and len(self.saved()) < MAX_TARGETS:
                saved = self.saved()
                saved.append({"label": found, "selector": selector})
                self.commit(saved, len(saved) - 1)
                return

    def forget(self):
        saved = self.saved()
        if not saved:
            return
        if self.armed != self.index():
            # Two steps, so one slip cannot remove a pair.
            self.armed = self.index()
            self.forget_button.set_label("Press again to forget")
            return
        selector = saved[self.index()]["selector"]
        self.armed = None
        self.forget_button.set_label("Forget")

        def done(ok, text):
            self.forget_row.set_subtitle(text if not ok else "Forgotten")
            if ok:
                current = self.saved()
                now = [t for t in current if t["selector"] != selector]
                self.commit(now, min(self.index(), max(0, len(now) - 1)))
                self.search(True)
        try:
            self.action.bridge.forget(selector, done)
        except Refused:
            self.forget_row.set_subtitle("Busy. Try again")

    def pair_detail(self, snapshot):
        """A balance pair's name says nothing about its devices: show them."""
        if self.domain.key != "balance":
            return
        line = next((d for d in (snapshot.get("card") or {}).get("details", [])
                     if d.startswith("Left ")), None)
        self.active.set_subtitle(line or "Touch the dial to cycle")

    def chose(self, *_):
        """Only the Add button follows the pick: rebuilding the list here would
        fire this handler again."""
        chosen = self.pick.get_selected()
        self.add_button.set_sensitive(0 < chosen <= len(self.available)
                                      and len(self.saved()) < MAX_TARGETS)

    def search(self, fresh=False, then=None):
        self.pick.set_subtitle("Searching…")
        self.refresh_button.set_sensitive(False)

        def done(results):
            self.found = list(results)
            self.action.known = self.found
            heal(self.action, self.found)
            self.refresh_button.set_sensitive(True)
            self.scope.rebuild()
            self.sync()
            if then:
                then()
            self.pick.set_subtitle(
                f"{len(self.available)} available" if self.available else
                "Nothing new found" if self.found else "Nothing found. Is Manifold running?")
        try:
            self.action.bridge.discover(self.action.domain, done, fresh)
        except Refused:
            self.refresh_button.set_sensitive(True)
            self.pick.set_subtitle("Busy. Try Refresh in a moment")

    def select(self, *_):
        if self.editing:
            return
        saved = self.saved()
        index = self.active.get_selected()
        # GTK delivers a notification raised inside a handler only after the
        # handler returns, when `editing` is already off. So this must be a no-op
        # for the index that is already saved, or rebuilding the list loops.
        if index < len(saved) and index != self.index():
            self.commit(saved, index)

    def add(self):
        saved = self.saved()
        chosen = self.pick.get_selected()
        if 0 < chosen <= len(self.available) and len(saved) < MAX_TARGETS:
            name, selector = self.available[chosen - 1]
            saved.append({"label": name, "selector": selector})
            self.commit(saved, len(saved) - 1)

    def move(self, step):
        saved, index = self.saved(), self.index()
        other = index + step
        if 0 <= other < len(saved):
            saved[index], saved[other] = saved[other], saved[index]
            self.commit(saved, other)

    def drop(self):
        saved, index = self.saved(), self.index()
        if saved:
            saved.pop(index)
            self.commit(saved, min(index, max(0, len(saved) - 1)))


def linked(action, targets, title, subtitle, domain, key, noun):
    """A second selector saved on the active target: an input's monitor stream
    or a player's shared bus. Read when clicked, so it follows the active
    target and never a stale one."""
    row = ui.choice(title, subtitle, enable_search=True)
    state = {"found": []}

    def current():
        saved = action.get_settings().get("targets", [])
        return saved[targets.index()] if saved else None

    def show():
        target = current()
        names = [name for name, _ in state["found"]]
        # Keep the person's pick when the active target changes under it.
        ui.model(row, ["Choose…"] + names, row.get_selected())
        row.set_subtitle(
            "Add a target first" if target is None else
            f"In use: {target.get(key + '_label') or noun}" if target.get(key) else subtitle)
        use.set_sensitive(target is not None and row.get_selected() > 0)
        clear.set_sensitive(bool(target and target.get(key)))

    def update(results):
        state["found"] = list(results)
        show()

    def store(selector, label):
        settings = action.get_settings()
        saved = settings.get("targets", [])
        if not saved:
            return
        target = saved[targets.index()]
        if selector is None:
            target.pop(key, None)
            target.pop(key + "_label", None)
        else:
            target[key], target[key + "_label"] = selector, label
        action.set_settings(settings)
        action.linked_changed()
        show()

    def use_it():
        index = row.get_selected()
        if 0 < index <= len(state["found"]):
            name, selector = state["found"][index - 1]
            store(selector, name)

    use = ui.button("Use", use_it)
    clear = ui.button("Clear", lambda: store(None, None))
    refresh = ui.button("Refresh", lambda: action.bridge.discover(domain, update, True))
    for widget in (refresh, use, clear):
        row.add_suffix(widget)
    row.connect("notify::selected", lambda *_: use.set_sensitive(
        current() is not None and row.get_selected() > 0))
    try:
        action.bridge.discover(domain, update)
    except Refused:
        pass
    show()
    targets.on_change.append(show)
    return row


def choose_icon(scope, field, key="icon"):
    """Ask the host's asset manager for a picture and keep it if it can be drawn."""
    def note(text):
        field.show(scope.shown(key), scope.own(key) is not None, text)

    def chosen(path):
        if path and dial.custom_icon(path):
            scope.write(key, path)
        elif path:
            note("Unsupported image. Use PNG, JPEG or WebP")

    ui.pick_asset(chosen, lambda: note("StreamController's asset picker is unavailable"))


GESTURES = {"key": "Press key", "right": "Turn right", "left": "Turn left",
            "press": "Press dial", "touch": "Touch", "hold": "Hold touch"}


def gesture_rows(action, domain):
    """One row per gesture: what it does. The host keeps the assignments; this is
    the same data as its own Event Assigner, put where the other settings are."""
    rows = []
    for name, label in GESTURES.items():
        if (name == "key") == action.is_dial:
            continue
        event = EVENTS[name]()
        row = ui.choice(label)
        labels = ["Nothing"] + [op.label for op in domain.ops]

        def current(event=event):
            chosen = action.event_manager.get_event_map().get(event)
            ids = [op.id for op in domain.ops]
            return 1 + ids.index(chosen.id) if chosen and chosen.id in ids else 0

        def show(row=row, current=current):
            ui.model(row, labels, current())

        def picked(row, *_, event=event, current=current):
            index = row.get_selected()
            if index == current():      # also true while the list is being filled
                return
            assigner = (action.event_manager.get_event_assigner_by_id(domain.ops[index - 1].id)
                        if index > 0 else None)
            action.set_event_assignment(event, assigner)

        show()
        row.connect("notify::selected", picked)
        rows.append(row)
    return rows


def build(action):
    """The rows StreamController shows for one action."""
    domain = DOMAINS[action.domain]
    scope = ActionScope(action)
    targets = Targets(action, scope)
    rows = list(targets.rows)
    if action.domain == "inputs":
        rows.append(linked(action, targets, "Monitor stream",
                           "An existing playback stream for the selected input",
                           "playback", "monitor", "a stream"))
    if action.domain in ("players", "last-player"):
        rows.append(linked(action, targets, "Shared volume bus",
                           "Changes all audio on this bus",
                           "buses", "bus", "a bus"))

    def field(make, key, *args, **kwargs):
        changed, reset = scope.edit(key)
        return scope.add(key, make(*args, changed=changed, reset=reset, **kwargs))

    # One "Appearance" section: what it is called, what it shows, how the bar looks.
    name = field(ui.text, "name", "Display name")
    icon = ui.picture("Icon", lambda: choose_icon(scope, icon),
                      lambda: scope.write("icon", None))
    scope.add("icon", icon)
    # A balance tile has side icons instead of a main one.
    look = [name.row] if domain.bar == "position" else [name.row, icon.row]
    sides = {}
    if action.is_dial and domain.bar != "position":
        look.append(field(ui.switch, "icons", "Show icon or artwork", "").row)
    if action.is_dial:
        look.append(field(ui.spin, "height", "Bar height", "Pixels",
                          *prefs.LIMITS["height"], 1, 0).row)
    if domain.bar == "position":
        for key, title in (("left_icon", "Left icon"), ("right_icon", "Right icon")):
            side = ui.picture(title, lambda key=key: choose_icon(scope, sides[key], key),
                              lambda key=key: scope.write(key, None))
            sides[key] = scope.add(key, side)
            look.append(side.row)
        look.append(field(ui.switch, "side_labels", "Show L and R", "Letters at the ends when there is no icon").row)
        look.append(field(ui.switch, "ticks", "Show tick marks", "").row)
    if domain.bar == "metric":
        for key, title, hint in (
                ("graph", "History graph", "Last 60 visible samples"),
                ("show_amount", "Show amount", "Memory and storage instead of percentage"),
                ("show_total", "Include capacity", "Show used and total amounts"),
                ("decimal_units", "Decimal units", "Use powers of 1000 for bytes"),
                ("bits", "Bits per second", "For transfer rates"),
                ("fahrenheit", "Fahrenheit", "For temperature readings")):
            look.append(field(ui.switch, key, title, hint).row)
        for key, title in (("metric_icon_size", "Icon size"), ("metric_icon_x", "Icon horizontal offset"),
                           ("metric_icon_y", "Icon vertical offset")):
            look.append(field(ui.spin, key, title, "Pixels", *prefs.LIMITS[key], 1, 0).row)
        for key, title in (("range_min", "Minimum"), ("range_max", "Maximum")):
            look.append(field(ui.spin, key, title, "Native units · zero maximum uses automatic scale",
                              *prefs.LIMITS[key], 1, 0).row)
    if domain.meter:
        if action.is_dial:
            look.append(field(ui.switch, "volume_fill", "Show volume behind activity", "").row)
        look.append(field(ui.switch, "meter", "Live meter",
                          "Meter while visible. Microphones need this on").row)
        look.append(field(ui.switch, "show_peak", "Show peak marker", "").row)
        look.append(field(ui.switch, "latch", "Keep clipping indicator until reset", "").row)

    controls = gesture_rows(action, domain)
    if domain.bar != "metric":
        controls.append(field(ui.spin, "step", "Step", "Percent of the range per click", 0.001, 100, 0.1, 3).row)

    names = [("colour", "Bar colour", "Automatic follows the kind of control")]
    if domain.bar == "position":
        names = [("colour", "Accent colour", "Value text and icon"),
                 ("left_colour", "Left side colour", "Fill when leaning left"),
                 ("right_colour", "Right side colour", "Fill when leaning right"),
                 ("handle_colour", "Handle colour", "")]
    if action.is_dial:
        names += [("background", "Track colour", "")]
        if domain.meter:
            names += [("activity", "Activity colour", ""), ("peak_colour", "Peak colour", "")]
    colours = [field(ui.colour, key, title, hint).row for key, title, hint in names]
    clear = Adw.ActionRow(title="Reset all colours", subtitle="Back to automatic here")
    clear.add_suffix(ui.button("Reset", lambda: scope.clear([k for k, _, _ in names])))
    colours.append(clear)

    # A picture of the tile, so a change can be seen without looking at the deck.
    rows_before = []
    if action.is_dial or domain.bar == "metric":
        picture, show = ui.preview(*((200, 100) if action.is_dial else (144, 144)))
        action.preview = show
        show(getattr(action, "shown", None))
        rows_before.append(picture)

    scope.refresh()
    return [*rows_before,
            ui.section("Target", f"What this {domain.label.lower()} controls", rows, True),
            scope.row,
            ui.section("Appearance", "Name, icon and bar", look),
            ui.section("Colours", "Bar colours", colours),
            ui.section("Controls", "How the dial moves it", controls)]


def summary(plugin):
    state = plugin.bridge.summary()
    return [("Manifold", "Connected" if state["connected"] else
             "Not connected. It connects while a control is on screen"),
            ("Protocol", f"Version {state['protocol']} · " + ", ".join(state["features"])
             if state["protocol"] else "Not yet negotiated"),
            ("Controls on screen", str(state["bindings"])),
            ("Live meters", str(state["meters"]))]


def plugin_area(plugin):
    """The plugin's own settings page: defaults every action starts from."""
    group = Adw.PreferencesGroup(title="Appearance")
    scope = PluginScope(plugin)

    status = Adw.ExpanderRow(title="Status", subtitle="Read-only")
    lines = []
    for title, _ in summary(plugin):
        row = Adw.ActionRow(title=title)
        row.add_css_class("property")
        status.add_row(row)
        lines.append(row)

    def update(*_):
        for row, (title, subtitle) in zip(lines, summary(plugin)):
            row.set_title(title)
            row.set_subtitle(subtitle)
    status.connect("notify::expanded", update)
    update()
    group.add(status)

    def field(make, key, *args):
        changed, reset = scope.edit(key)
        return scope.add(key, make(*args, changed=changed, reset=reset))

    bars = [field(ui.spin, "height", "Bar height", "Pixels", *prefs.LIMITS["height"], 1, 0).row,
            field(ui.spin, "radius", "Corner radius", "Pixels", *prefs.LIMITS["radius"], 1, 0).row,
            field(ui.spin, "border", "Border width", "Pixels", *prefs.LIMITS["border"], 1, 0).row]
    metrics = [field(ui.switch, "graph", "History graph", "Keep up to 60 samples while visible").row,
               field(ui.switch, "decimal_units", "Decimal units", "Use powers of 1000 for bytes").row,
               field(ui.switch, "show_amount", "Show amount", "For memory and storage").row]
    meters = [field(ui.spin, "inset", "Meter inset", "Space around the activity fill",
                    *prefs.LIMITS["inset"], 1, 0).row,
              field(ui.spin, "peak_width", "Peak marker width", "Pixels",
                    *prefs.LIMITS["peak_width"], 1, 0).row,
              field(ui.switch, "show_peak", "Show peak marker", "").row,
              field(ui.switch, "latch", "Keep clipping indicator until reset", "").row]
    controls = [field(ui.spin, "step", "Default step", "Percent of the range per click. "
                      "An action or a target can override it", 0.001, 100, 0.1, 3).row,
                field(ui.switch, "icons", "Show icon or artwork", "").row,
                field(ui.switch, "volume_fill", "Show volume behind activity", "").row]
    colours = [field(ui.colour, key, title, hint).row for key, title, hint in (
        ("colour", "Bar colour", "Automatic follows the kind of control"),
        ("background", "Track colour", ""), ("activity", "Activity colour", ""),
        ("peak_colour", "Peak colour", ""))]
    fonts = font_row(plugin) + font_row(plugin, "info_font", "Info font", "Values and status under the name")
    for title, subtitle, rows in (("Font", "Names on dials", fonts), ("Bars", "Size and shape", bars),
                                  ("System metrics", "Default display for readings", metrics),
                                  ("Activity meters", "Inset, peak and clipping", meters),
                                  ("Controls", "Defaults for every action", controls),
                                  ("Colours", "Defaults for every action", colours)):
        if rows:
            group.add(ui.section(title, subtitle, rows, title == "Font"))
    scope.refresh()
    return group


def font_row(plugin, key="font", title="Name font", subtitle="Names and titles · 8–22 px"):
    """The host's own font chooser, with its own revert button."""
    try:
        from src.backend.DeckManagement.HelperMethods import (
            find_fallback_font, get_pango_font_description, get_values_from_pango_font_description)
        from src.windows.mainWindow.elements.Sidebar.elements.LabelEditor import FontChooserButton
    except ImportError:
        return []
    row = Adw.ActionRow(title=title, subtitle=subtitle)
    chooser = FontChooserButton()
    row.add_suffix(chooser)

    def show():
        chosen = prefs.font_choice(plugin.get_settings(), key) or {
            "family": find_fallback_font(), "size": prefs.DEFAULTS["title_size"],
            "weight": 400, "style": "normal"}
        chooser.button.set_font_desc(get_pango_font_description(
            chosen["family"], chosen["size"], chosen["weight"], chosen["style"]))
        chooser.revert_button.set_visible(prefs.font_choice(plugin.get_settings(), key) is not None)

    def save(value):
        settings = dict(plugin.get_settings())
        if value is None:
            settings.pop(key, None)
        else:
            settings[key] = value
        plugin.set_settings(settings)
        plugin.restyle()
        show()

    def picked(button):
        family, size, weight, style = get_values_from_pango_font_description(button.get_font_desc())
        save({"family": family, "size": size, "weight": int(weight), "style": style})

    chooser.button.connect("font-set", picked)
    chooser.revert_button.connect("clicked", lambda _: save(None))
    show()
    return [row]
