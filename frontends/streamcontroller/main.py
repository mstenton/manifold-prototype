"""StreamController integration. All selection and action identities are opaque."""
import math
import time
from decimal import Decimal, InvalidOperation
from gi.repository import Adw, GLib, Gtk
from PIL import Image, ImageDraw, ImageFont
from src.backend.PluginManager.PluginBase import PluginBase
from src.backend.PluginManager.ActionCore import ActionCore
from src.backend.PluginManager.ActionHolder import ActionHolder
from src.backend.PluginManager.ActionInputSupport import ActionInputSupport
from src.backend.PluginManager.EventAssigner import EventAssigner
from src.backend.DeckManagement.InputIdentifier import Input
from . import dial
from .bridge import Bridge
from .client import Refused


def dispatch(callback, *args):
    def once():
        callback(*args)
        return False
    GLib.idle_add(once)


EVENTS = {"key": Input.Key.Events.DOWN, "press": Input.Dial.Events.DOWN,
          "right": Input.Dial.Events.TURN_CW, "left": Input.Dial.Events.TURN_CCW,
          "touch": Input.Dial.Events.SHORT_TOUCH_PRESS}
LEVEL = {"key": "output-mute", "press": "output-mute", "left": "audio-set-level",
         "right": "audio-set-level", "touch": "cycle"}


class SurfaceAction(ActionCore):
    defaults = LEVEL
    monitoring = False
    monitor_timer = None

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.has_configuration = True
        self.slot = None
        self.is_dial = type(self.input_ident) is Input.Dial
        self.dial_base = None
        self.visibility_timer = None
        self.meter_timer = self.bar = None
        self.active = False
        self.pending_status = None
        self.feedback = None
        self.last = None
        self.current = {}
        self.pixels = None
        for name, event in EVENTS.items():
            self.add_event_assigner(EventAssigner(
                id=name, ui_label=name.title(), default_events=[event],
                callback=lambda data, gesture=name: dispatch(self.gesture, gesture)))

    @property
    def bridge(self):
        return self.plugin_base.bridge

    def on_ready(self):
        dispatch(self.ready)

    def ready(self):
        self.active = True
        self.sync()

    def on_tick(self):
        dispatch(self.sync)

    def visible(self):
        if not self.active or not self.page:
            return False
        deck = self.page.deck_controller
        cell = self.get_input()
        return (deck.get_page_for_input(self.input_ident) is self.page
                and not deck.screen_saver.showing and cell is not None
                and cell.state == self.state and self.get_is_present())

    def update_meter(self):
        if not self.slot or not self.active or not self.page:
            self.release()
            return False
        previous = self.bar
        sample = self.slot.sample
        level = self.current.get("level")
        if sample is None or level is None or self.current.get("status") != "Ready":
            self.rms = self.peak = self.hold = 0
            self.updated = self.clip_until = 0
            self.bar = None
        else:
            rms, peak, clip = sample
            now = time.monotonic()
            if self.is_dial:
                dt = now - self.updated if self.updated else .04
                self.updated = now
                self.rms += (rms - self.rms) * -math.expm1(-dt / (.035 if rms > self.rms else .20))
                if peak >= self.peak:
                    self.peak, self.hold = peak, now + .25
                elif now > self.hold:
                    self.peak += (peak - self.peak) * -math.expm1(-min(dt, now-self.hold) / .18)
                if clip:
                    self.clip_until = now + .65
            else:
                self.rms = round(self.rms * .65 + rms * .35)
                if peak >= self.peak or now >= self.hold:
                    self.peak, self.hold = peak, now + .4
            self.latched = (self.latched or clip) and self.latch_enabled
            width = round((dial.WIDTH if self.is_dial else 136) * level / 1000)
            self.bar = (width, round(width * self.rms / 1000),
                        round(width * self.peak / 1000) if self.show_peak else 0,
                        clip or self.latched or now < self.clip_until)
        if previous != self.bar:
            if self.dial_base:
                if self.visible():
                    self.set_media(image=dial.paint(self.dial_base, self.bar))
            elif not self.feedback:
                self.draw()
        return True

    def check_visibility(self):
        # StreamController ticks only the active page. A cached page can
        # disappear without removal and without receiving one final tick.
        if self.visible():
            return True
        self.visibility_timer = None
        self.sync()
        return False

    def cancel_status(self):
        if self.pending_status:
            GLib.source_remove(self.pending_status)
            self.pending_status = None

    def defer_status(self, message=None):
        if self.pending_status:
            return
        slot = self.slot

        def display():
            self.pending_status = None
            if slot is self.slot and self.visible():
                self.draw(message)
            return False
        self.pending_status = GLib.timeout_add(300, display)

    def release(self):
        self.cancel_status()
        if self.visibility_timer:
            GLib.source_remove(self.visibility_timer)
            self.visibility_timer = None
        if self.meter_timer:
            GLib.source_remove(self.meter_timer)
        self.meter_timer = self.bar = None
        self.rms = self.peak = self.hold = 0
        self.updated = self.clip_until = 0
        self.latched = False
        if self.slot:
            self.bridge.hide(self.slot)
        self.slot = self.last = self.pixels = self.dial_base = None
        self.current = {}
        if self.feedback:
            GLib.source_remove(self.feedback)
            self.feedback = None

    def active_target(self):
        settings = self.get_settings()
        targets = settings.get("targets", [])
        return targets[settings.get("index", 0) % len(targets)] if targets else {}

    def sync(self):
        if not self.visible():
            self.release()
            return
        settings = self.get_settings()
        targets = settings.get("targets", [])
        if not targets:
            self.release()
            self.draw("Choose target")
            return
        selector = self.active_target().get("monitor" if self.monitoring else "selector")
        if not selector:
            self.release()
            self.draw("Unavailable")
            return
        self.show_peak = settings.get("show_peak", True)
        self.latch_enabled = settings.get("latch") is True
        meter = ""
        if self.domain in ("inputs", "outputs") and not self.monitoring and self.active_target().get("meter", self.is_dial and self.domain == "outputs") is True:
            meter = "mic-meter" if self.domain == "inputs" else "meter"
        if self.slot and self.slot.selector == selector and getattr(self.slot, "meter", "") == meter:
            return
        self.release()
        try:
            domain = "playback" if self.monitoring else self.domain
            legacy = {"inputs": "device-inputs", "players": "fixed-players", "playback": "monitor-streams"}
            if isinstance(selector, dict) and domain in legacy and selector.get("domain") == legacy[domain]:
                domain = legacy[domain]
            self.slot = self.bridge.show(selector, self.changed, domain, meter)
            self.visibility_timer = GLib.timeout_add(200, self.check_visibility)
            if meter:
                self.meter_timer = GLib.timeout_add(40, self.update_meter)
            if self.is_dial:
                self.defer_status("Connecting")
            else:
                self.draw("Connecting")
        except Refused as error:
            self.draw(str(error))

    def changed(self, slot, snapshot, pixels):
        if slot is not self.slot or not self.visible():
            return
        self.current, self.pixels = snapshot, pixels
        if self.is_dial and snapshot.get("status") not in ("Ready", "UnknownOutcome", "TimedOut", "Denied"):
            self.bar = self.dial_base = self.last = None
            self.defer_status()
            return
        self.cancel_status()
        if snapshot.get("level") is None or snapshot.get("status") != "Ready":
            self.bar = None
            self.latched = False
        if snapshot["status"] in ("UnknownOutcome", "TimedOut"):
            self.flash("Check result")
            return
        if not self.feedback or snapshot["status"] != "Ready":
            self.draw()

    def gesture(self, gesture):
        if not self.visible() or not self.slot:
            return
        settings = self.get_settings()
        action = settings.get(gesture, self.defaults.get(gesture))
        if action == "reset-clip":
            self.latched = False
            self.clip_until = 0
            return
        if action == "cycle":
            targets = settings.get("targets", [])
            if targets:
                settings["index"] = (settings.get("index", 0) + 1) % len(targets)
                self.set_settings(settings)
                self.sync()
            return
        self.perform(self.slot, self.current, action, gesture)

    def perform(self, slot, snapshot, action, gesture, prefix=""):
        settings = self.appearance()
        if self.is_dial and gesture in ("left", "right"):
            if not snapshot or self.pending_status:
                return
            level = snapshot.get("level", snapshot.get("card", {}).get("progress"))
            if action in ("audio-set-level", "balance-adjust") and (
                    (gesture == "right" and level == 1000) or
                    (gesture == "left" and level == 0)):
                return
        offer = next((a for a in snapshot.get("actions", []) if a["id"] == action), None)
        if not offer or offer["reason"] or snapshot["status"] != "Ready":
            if self.is_dial and snapshot.get("status") != "Ready":
                return
            self.flash("Unavailable")
            return
        argument = None
        if offer["schema"] == "delta":
            try:
                scale = offer["limits"]["scale"]
                step = Decimal(str(settings.get("step", "2.5"))) * scale
                if not 1 <= step <= offer["limits"]["max"] or int(step) != step:
                    raise ValueError()
                argument = int(step) * (-1 if gesture == "left" else 1)
            except (InvalidOperation, ValueError):
                self.flash("Invalid step")
                return
        elif offer["schema"] != "none":
            self.flash("Unsupported")
            return
        try:
            self.bridge.invoke(slot, action, argument)
            # Keep the measured level visible while a dial is turning.
            if not self.is_dial or (prefix and not getattr(self, "volume_mode", False)):
                self.flash(prefix + (offer["label"] if argument is None else f"{argument / scale:+g}%"))
        except Refused as error:
            self.flash(str(error))

    def flash(self, message):
        if self.feedback:
            GLib.source_remove(self.feedback)
        self.draw(message)

        def restore():
            self.feedback = None
            if self.visible():
                self.draw()
            return False
        self.feedback = GLib.timeout_add(950, restore)

    def draw_dial(self, settings, message):
        kind = "monitor" if self.monitoring else self.domain
        snapshot = self.current
        if getattr(self, "volume_mode", False):
            kind = "bus"
            snapshot = self.bus_state or {}
        card = snapshot.get("card", {})
        title = card.get("title") or self.active_target().get("label") or kind.title()
        if kind not in ("bus", "monitor"):
            title = settings.get("name") or self.active_target().get("name") or title
        details = card.get("details", [])
        level = snapshot.get("level", card.get("progress"))
        ready = snapshot.get("status") == "Ready"
        muted = card.get("glyph") == "\uf026"
        playing = card.get("glyph") == "\uf04b"
        if not ready:
            message = message or snapshot.get("status", "Offline")
        detail = details[0] if details else ""
        signature = (kind, title, detail, level, muted, playing, settings.get("colour"),
                     settings.get("icon"), self.pixels, message, ready, settings.get("icons", True),
                     settings.get("title_size", 18), settings.get("height", 22),
                     settings.get("volume_fill", True), settings.get("radius", 8),
                     settings.get("border", 2), settings.get("inset", 3),
                     settings.get("peak_width", 5), settings.get("background", ""),
                     settings.get("activity", ""), settings.get("peak_colour", ""))
        if self.last != signature:
            self.dial_base = dial.header(*signature)
            self.set_media(image=dial.paint(self.dial_base, self.bar))
            self.last = signature

    def appearance(self):
        return {**self.get_settings(), **self.active_target().get("appearance", {})}

    def draw(self, message=None):
        settings = self.appearance()
        if self.is_dial:
            self.draw_dial(settings, message)
            return
        card = self.current.get("card", {})
        if self.current.get("status") != "Ready":
            message = message or self.current.get("status", "Offline")
        title = "Monitor" if self.monitoring else settings.get("name") or self.active_target().get("name") or card.get("title", "")
        details = card.get("details", [])
        detail = " · ".join(details)
        if self.domain == "balance" and len(details) > 1:
            detail = details[1].split(" · ")[0]
        colour = settings.get("colour") or "#52dfbf"
        icon = settings.get("icon") or card.get("glyph", "")
        signature = (message, title, detail, colour, icon, card.get("progress"), self.pixels, self.bar)
        if signature == self.last:
            return
        image = Image.new("RGB", (144, 144), "#111923")
        draw = ImageDraw.Draw(image)
        if self.pixels and not settings.get("icon"):
            image.paste(Image.frombytes("RGBA", (64, 64), self.pixels), (40, 4))
        else:
            try:
                draw.text((72, 34), icon[:3], font=ImageFont.load_default(size=32),
                          fill=colour, anchor="mm")
            except ValueError:
                colour = "#52dfbf"
        for y, text, size in [(82, message or title, 17), (111, detail, 13)]:
            font = ImageFont.load_default(size=size)
            text = text[:32]
            while text and draw.textlength(text, font=font) > 136:
                text = text[:-1]
            draw.text((72, y), text, fill="white", font=font, anchor="mm")
        progress = card.get("progress")
        if progress:
            try:
                draw.rectangle((4, 134, 4 + 136 * progress / 1000, 139), fill=colour)
            except ValueError:
                pass
        if self.bar:
            width, rms, peak, clip = self.bar
            if width:
                draw.rectangle((4, 132, 3 + width, 139), fill="#334355")
            if rms:
                draw.rectangle((4, 132, 3 + rms, 139), fill="#52dfbf")
            if peak:
                draw.line((3 + peak, 132, 3 + peak, 139), fill="white")
            if clip:
                draw.ellipse((130, 4, 139, 13), fill="#ff5050")
        self.set_media(image=image)
        self.last = signature

    def get_config_rows(self):
        rows = []
        chooser = Adw.ActionRow(title="Add target in cycle order")
        button = Gtk.Button(label="Find")
        chooser.add_suffix(button)
        rows.append(chooser)
        choices = Adw.ComboRow(title="Available targets")
        choices.set_enable_search(True)
        rows.append(choices)
        found = []

        def update(results):
            found[:] = results
            choices.set_model(Gtk.StringList.new([name for name, _ in results]))
            button.set_label("Refresh" if results else "Retry")

        def discover(_):
            try:
                self.bridge.discover(self.domain, update)
            except Refused:
                button.set_label("Busy")
        button.connect("clicked", discover)
        order = Adw.ActionRow(title="Cycle order")
        rows.append(order)
        selected = Adw.ComboRow(title="Active target", enable_search=True)
        rows.append(selected)
        editing = False

        meter_rows = []

        def targets(mode):
            nonlocal editing
            if editing:
                return
            settings = self.get_settings()
            saved = list(settings.get("targets", []))
            if mode == "add" and choices.get_selected() < len(found):
                name, selector = found[choices.get_selected()]
                if not any(t["selector"] == selector for t in saved):
                    saved.append({"label": name, "selector": selector})
            index = settings.get("index", 0) % max(1, len(saved))
            if mode == "select" and selected.get_selected() < len(saved):
                index = selected.get_selected()
            if mode == "remove" and saved:
                saved.pop(index)
                index = min(index, max(0, len(saved)-1))
            if mode == "earlier" and index:
                saved.insert(index-1, saved.pop(index))
                index -= 1
            names = [t.get("name") or t.get("label") or "Target" for t in saved]
            if mode != "select":
                editing = True
                selected.set_model(Gtk.StringList.new(names))
                selected.set_selected(index if saved else Gtk.INVALID_LIST_POSITION)
                editing = False
            order.set_subtitle(" → ".join(names) or "Empty")
            if mode:
                settings.update(targets=saved, index=index)
                self.set_settings(settings)
                self.sync()
                rebuild_styles()
                if self.domain in ("inputs", "outputs"):
                    refresh_meters()

        selected.connect("notify::selected", lambda *_: targets("select"))
        for label, mode in [("Add", "add"), ("Move up", "earlier"), ("Remove", "remove")]:
            control = Gtk.Button(label=label)
            control.connect("clicked", lambda _, value=mode: targets(value))
            order.add_suffix(control)
        targets(None)
        styles = Adw.ExpanderRow(title="Individual target settings")
        rows.append(styles)
        groups = []

        def rebuild_styles():
            for old in groups:
                styles.remove(old)
            groups.clear()
            for target in self.get_settings().get("targets", []):
                group = Adw.ExpanderRow(title=target.get("label") or target.get("name") or "Target", use_markup=False)
                styles.add_row(group)
                groups.append(group)
                style = target.get("appearance", {})

                def store(key, value, selector=target["selector"]):
                    settings = self.get_settings()
                    for item in settings["targets"]:
                        if item["selector"] == selector:
                            custom = item.setdefault("appearance", {})
                            if value:
                                custom[key] = value
                            else:
                                custom.pop(key, None)
                    self.set_settings(settings)
                    if self.visible() and self.active_target().get("selector") == selector:
                        self.draw()

                for key, title in [("name", "Display name"), ("step", "Dial step (%)"),
                                   ("colour", "Accent colour"), ("background", "Track colour"),
                                   ("activity", "Activity colour"), ("peak_colour", "Peak colour")]:
                    entry = Adw.EntryRow(title=title)
                    entry.set_text(str(style.get(key, "")))
                    entry.connect("changed", lambda widget, k=key, save=store: save(k, widget.get_text()))
                    group.add_row(entry)
                icon = Adw.EntryRow(title="Icon text or image path")
                icon.set_text(style.get("icon", ""))
                icon.connect("changed", lambda widget, save=store: save("icon", widget.get_text()))
                choose = Gtk.Button(label="Choose image")
                icon.add_suffix(choose)

                def browse(button, entry=icon):
                    dialog = Gtk.FileDialog(title="Choose a PNG, JPEG or WebP icon")
                    def picked(source, result):
                        try:
                            path = source.open_finish(result).get_path()
                            if path and dial.custom_icon(path):
                                entry.set_text(path)
                            elif path:
                                entry.set_title("Unsupported image")
                        except GLib.Error:
                            pass
                    dialog.open(button.get_root(), None, picked)

                choose.connect("clicked", browse)
                group.add_row(icon)

        rebuild_styles()
        appearance = Adw.ExpanderRow(title="Appearance defaults")
        rows.append(appearance)

        def switch(group, key, title):
            row = Adw.SwitchRow(title=title)
            row.set_active(self.get_settings().get(key, True))
            row.connect("notify::active", lambda widget, _: self.save(key, widget.get_active()))
            group.add_row(row)

        if self.is_dial:
            switch(appearance, "icons", "Show icon or album artwork")
            for key, title, default, values in [
                    ("title_size", "Title size", 18, list(range(14, 23))),
                    ("height", "Bar height", 22, list(range(12, 29))),
                    ("radius", "Corner radius", 8, list(range(15))),
                    ("border", "Bar border", 2, list(range(7))),
                    ("inset", "Activity inset", 3, list(range(7))),
                    ("peak_width", "Peak width", 5, list(range(2, 9)))]:
                if key in ("inset", "peak_width") and self.domain not in ("inputs", "outputs"):
                    continue
                row = Adw.ComboRow(title=title, model=Gtk.StringList.new([f"{v} px" for v in values]))
                row.set_selected(values.index(self.get_settings().get(key, default)))
                row.connect("notify::selected", lambda widget, _, k=key, opts=values:
                            self.save(k, opts[widget.get_selected()]) if widget.get_selected() < len(opts) else None)
                appearance.add_row(row)
        for key, label in [("name", "Display name"), ("icon", "Icon text"),
                           ("colour", "Accent colour"), ("background", "Track colour"),
                           ("activity", "Activity colour"), ("peak_colour", "Peak colour"),
                           ("step", "Dial step (%)")]:
            if key in ("activity", "peak_colour") and self.domain not in ("inputs", "outputs"):
                continue
            if not self.is_dial and key in ("background", "activity", "peak_colour"):
                continue
            row = Adw.EntryRow(title=label)
            row.set_text(str(self.get_settings().get(key, "" if key != "step" else "2.5")))
            row.connect("changed", lambda widget, k=key: self.save(k, widget.get_text()))
            if key == "step":
                rows.append(row)
            elif key in ("colour", "background", "activity", "peak_colour") and hasattr(Gtk, "ColorDialogButton"):
                picker = Gtk.ColorDialogButton(dialog=Gtk.ColorDialog(with_alpha=False))
                rgba = picker.get_rgba()
                if rgba.parse(row.get_text() or dial.ACCENT.get(self.domain, "#83ed9c")):
                    picker.set_rgba(rgba)

                def picked(widget, _, entry=row):
                    c = widget.get_rgba()
                    entry.set_text("#" + "".join(f"{round(v*255):02x}" for v in (c.red, c.green, c.blue)))

                picker.connect("notify::rgba", picked)
                row.add_suffix(picker)
                appearance.add_row(row)
            else:
                appearance.add_row(row)
        offers = [a for a in self.current.get("actions", []) if a["schema"] in ("none", "delta")]
        ids = ["cycle"] + (["monitor"] if self.domain == "inputs" else []) + [a["id"] for a in offers]
        labels = ["Cycle"] + (["Monitoring mode"] if self.domain == "inputs" else []) + [a["label"] for a in offers]
        if self.domain in ("inputs", "outputs"):
            ids.append("reset-clip")
            labels.append("Reset clipping")
            meters = Adw.ExpanderRow(title="Live meter")

            def toggle(widget, _, selector):
                settings = self.get_settings()
                for target in settings.get("targets", []):
                    if target.get("selector") == selector:
                        target["meter"] = widget.get_active()
                self.set_settings(settings)
                self.sync()

            def refresh_meters():
                for old in meter_rows:
                    meters.remove(old)
                meter_rows.clear()
                for target in self.get_settings().get("targets", []):
                    name = target.get("name") or target.get("label") or "Target"
                    enable = Adw.SwitchRow(title=name, subtitle="Meter while visible", use_markup=False)
                    enable.set_active(target.get("meter", self.is_dial and self.domain == "outputs") is True)
                    enable.connect("notify::active", toggle, target["selector"])
                    meters.add_row(enable)
                    meter_rows.append(enable)

            refresh_meters()
            latch = Adw.SwitchRow(title="Keep clipping indicator until reset")
            latch.set_active(self.get_settings().get("latch") is True)
            latch.connect("notify::active", lambda widget, _: self.save("latch", widget.get_active()))
            if self.is_dial:
                switch(meters, "volume_fill", "Show volume behind activity")
            switch(meters, "show_peak", "Show peak marker")
            meters.add_row(latch)
            rows.append(meters)
        if self.domain in ("players", "last-player"):
            ids.extend(["bus-level", "bus-mute", "bus-mode"])
            labels.extend(["Shared bus level", "Shared bus mute", "Switch playback / volume"])
        gestures = Adw.ExpanderRow(title="Controls")
        rows.append(gestures)
        for gesture in EVENTS:
            if (gesture == "key") == self.is_dial:
                continue
            row = Adw.ComboRow(title=gesture.title(), model=Gtk.StringList.new(labels))
            selected = self.get_settings().get(gesture, self.defaults.get(gesture))
            row.set_selected(ids.index(selected) if selected in ids else Gtk.INVALID_LIST_POSITION)
            row.connect("notify::selected", lambda widget, _, key=gesture:
                        self.save(key, ids[widget.get_selected()]) if widget.get_selected() < len(ids) else None)
            gestures.add_row(row)
        return rows

    def save(self, key, value):
        settings = self.get_settings()
        settings[key] = value
        self.set_settings(settings)
        self.show_peak = settings.get("show_peak", True)
        self.latch_enabled = settings.get("latch") is True
        if self.visible():
            self.draw()

    def on_removed_from_cache(self):
        self.active = False
        dispatch(self.release)

    on_disconnect = on_removed_from_cache


class Output(SurfaceAction):
    domain = "outputs"


class Microphone(SurfaceAction):
    domain = "inputs"

    def end_monitor(self):
        if self.monitor_timer:
            GLib.source_remove(self.monitor_timer)
        self.monitor_timer = None
        self.monitoring = False

    def sync(self):
        if not self.visible():
            self.end_monitor()
        super().sync()

    def on_removed_from_cache(self):
        self.end_monitor()
        super().on_removed_from_cache()

    on_disconnect = on_removed_from_cache

    def gesture(self, gesture):
        if not self.visible():
            return
        settings = self.get_settings()
        action = settings.get(gesture, self.defaults.get(gesture))
        if action == "monitor":
            if not self.active_target().get("monitor"):
                self.flash("Choose stream")
                return
            if self.monitoring:
                self.end_monitor()
            else:
                self.monitoring = True
            self.sync()
        elif action == "cycle" and self.monitoring:
            self.end_monitor()
            self.sync()
            return
        else:
            super().gesture(gesture)
        if self.monitoring:
            if self.monitor_timer:
                GLib.source_remove(self.monitor_timer)

            def expire():
                self.monitor_timer = None
                self.monitoring = False
                self.sync()
                return False
            self.monitor_timer = GLib.timeout_add(5000, expire)

    def get_config_rows(self):
        rows = super().get_config_rows()
        refresh = Adw.ActionRow(title="Existing monitor playback stream")
        choose = Adw.ComboRow(title="For the selected input")
        found = []

        def update(results):
            found[:] = results
            choose.set_model(Gtk.StringList.new([name for name, _ in results]))

        def save(clear):
            settings = self.get_settings()
            targets = [dict(t) for t in settings.get("targets", [])]
            if not targets:
                return
            target = targets[settings.get("index", 0) % len(targets)]
            if clear:
                target.pop("monitor", None)
                if settings.get("touch") == "monitor" and not any(t.get("monitor") for t in targets):
                    settings.pop("touch")
            elif choose.get_selected() < len(found):
                target["monitor"] = found[choose.get_selected()][1]
                settings.setdefault("touch", "monitor")
            else:
                return
            settings["targets"] = targets
            self.set_settings(settings)
            self.end_monitor()
            self.sync()

        for label, callback in [("Find", lambda _: self.bridge.discover("playback", update)),
                                ("Use", lambda _: save(False)), ("Clear", lambda _: save(True))]:
            button = Gtk.Button(label=label)
            button.connect("clicked", callback)
            refresh.add_suffix(button)
        return rows + [refresh, choose]


class Balance(SurfaceAction):
    domain = "balance"
    defaults = {"key": "balance-center", "press": "balance-center", "touch": "cycle",
                "left": "balance-adjust", "right": "balance-adjust"}


class Player(SurfaceAction):
    volume_mode = False
    mode_timer = None
    bus_slot = None
    bus_state = None

    def end_mode(self):
        if self.mode_timer:
            GLib.source_remove(self.mode_timer)
        self.mode_timer = None
        self.volume_mode = False

    def arm_mode(self):
        self.end_mode()
        self.volume_mode = True

        def expire():
            self.mode_timer = None
            self.volume_mode = False
            if self.visible():
                self.draw()
            return False
        self.mode_timer = GLib.timeout_add(5000, expire)

    def draw(self, message=None):
        if self.volume_mode and not message and not self.is_dial:
            state = self.bus_state or {}
            card = state.get("card", {})
            message = "Bus " + card.get("title", "unavailable")
            if card.get("details"):
                message = card["details"][0] + " · " + message
        super().draw(message)

    def release_bus(self):
        self.end_mode()
        if self.bus_slot:
            self.bridge.hide(self.bus_slot)
        self.bus_slot = self.bus_state = None

    def release(self):
        self.release_bus()
        super().release()

    def sync(self):
        super().sync()
        bus = self.active_target().get("bus") if self.slot else None
        if self.bus_slot and self.bus_slot.selector != bus:
            self.release_bus()
        if bus and not self.bus_slot:
            try:
                self.bus_slot = self.bridge.show(bus, self.bus_changed, "buses")
            except Refused as error:
                self.flash(str(error))

    def bus_changed(self, slot, snapshot, pixels):
        if slot is self.bus_slot and self.visible():
            self.bus_state = snapshot
            if snapshot["status"] in ("UnknownOutcome", "TimedOut"):
                self.flash("Check bus")
            elif self.volume_mode and not self.feedback:
                self.draw()

    def gesture(self, gesture):
        if not self.visible():
            return
        action = self.get_settings().get(gesture, self.defaults.get(gesture))
        if action == "bus-mode":
            if self.volume_mode:
                self.end_mode()
            elif self.bus_slot:
                self.arm_mode()
            else:
                self.flash("Choose bus")
                return
            self.draw()
            return
        if self.volume_mode and action in ("player-next", "player-previous", "play-pause"):
            self.arm_mode()
            if action == "play-pause":
                action = "bus-mute"
            else:
                gesture = "left" if action == "player-previous" else "right"
                action = "bus-level"
        if action not in ("bus-level", "bus-mute"):
            return super().gesture(gesture)
        if not self.visible():
            return
        if (not self.bus_slot or not self.bus_state or self.bus_state.get("status") != "Ready"
                or self.bus_slot.selector != self.active_target().get("bus")):
            self.flash("Bus unavailable")
            return
        name = self.bus_state["card"]["title"]
        command = "audio-set-level" if action == "bus-level" else "output-mute"
        self.perform(self.bus_slot, self.bus_state, command, gesture, "Bus " + name[:6] + " ")

    def get_config_rows(self):
        rows = super().get_config_rows()
        current = (self.bus_state or {}).get("card", {}).get("title", "No active bus")
        row = Adw.ActionRow(title="Shared volume bus", subtitle=current + " · Changes all audio on this bus")
        row.set_use_markup(False)
        chooser = Adw.ComboRow(title="Virtual output")
        found = []
        selected = self.active_target().get("selector")

        def update(results):
            found[:] = results
            chooser.set_model(Gtk.StringList.new([name for name, _ in results]))

        def save(clear):
            settings = self.get_settings()
            targets = settings.get("targets", [])
            if not targets or not selected or selected != self.active_target().get("selector"):
                return
            target = targets[settings.get("index", 0) % len(targets)]
            if clear:
                target.pop("bus", None)
            elif chooser.get_selected() < len(found):
                target["bus"] = found[chooser.get_selected()][1]
            else:
                return
            self.set_settings(settings)
            self.sync()

        for label, callback in [("Find", lambda _: self.bridge.discover("buses", update)),
                                ("Use", lambda _: save(False)), ("Clear", lambda _: save(True))]:
            button = Gtk.Button(label=label)
            button.connect("clicked", callback)
            row.add_suffix(button)
        return rows + [row, chooser]

    domain = "players"
    defaults = {"key": "play-pause", "press": "play-pause", "touch": "cycle",
                "left": "player-previous", "right": "player-next"}


class LastPlayer(Player):
    domain = "last-player"


class ManifoldPlugin(PluginBase):
    def __init__(self):
        super().__init__()
        self.register()
        self.bridge = Bridge(dispatch)
        for cls, label in [(Output, "Output"), (Microphone, "Input"), (Player, "Player"), (LastPlayer, "Last playing"), (Balance, "Balance")]:
            self.add_action_holder(ActionHolder(
                plugin_base=self, action_core=cls, action_id_suffix=cls.domain,
                action_name=label, action_support={Input.Key: ActionInputSupport.UNTESTED,
                                                  Input.Dial: ActionInputSupport.UNTESTED,
                                                  Input.Touchscreen: ActionInputSupport.UNSUPPORTED}))

    def on_uninstall(self):
        self.bridge.close()
        super().on_uninstall()
