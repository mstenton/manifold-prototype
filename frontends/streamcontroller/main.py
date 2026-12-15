"""StreamController integration. All selection and action identities are opaque.

What an action offers, and what it is called, is in domains.py; how it looks is
prefs.py and dial.py; its settings pages are config.py. This file is the
lifecycle: binding to the daemon while visible, metering, and gestures.
"""
import logging
import math
import time
import weakref
from decimal import Decimal, InvalidOperation
from gi.repository import GLib
from PIL import Image, ImageDraw, ImageFont
from src.backend.PluginManager.PluginBase import PluginBase
from src.backend.PluginManager.ActionCore import ActionCore
from src.backend.PluginManager.ActionHolder import ActionHolder
from src.backend.PluginManager.ActionInputSupport import ActionInputSupport
from src.backend.PluginManager.EventAssigner import EventAssigner
from src.backend.DeckManagement.InputIdentifier import Input
from . import config, dial, metric, migrate, prefs
from .bridge import Bridge
from .client import Refused
from .domains import DOMAINS, EVENTS, LOCAL


def dispatch(callback, *args):
    def once():
        callback(*args)
        return False
    GLib.idle_add(once)


class SurfaceAction(ActionCore):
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
        self.preview = None     # set by an open settings page, to show what is drawn
        self.on_card = None     # the same page's hook for a new card from the daemon
        self.shown = None
        self.current = {}
        self.pixels = None
        # One host event assigner per operation: the host's own input editor is
        # the only place a gesture is mapped to a meaning.
        for op in DOMAINS[self.domain].ops:
            self.add_event_assigner(EventAssigner(
                id=op.id, ui_label=op.label,
                default_events=[EVENTS[op.event]()] if op.event else [],
                callback=lambda data, op=op: dispatch(self.operate, op)))
        if self.plugin_base is not None:
            self.plugin_base.actions.add(self)

    @property
    def bridge(self):
        return self.plugin_base.bridge

    def on_ready(self):
        dispatch(self.ready)

    def ready(self):
        self.migrate()
        self.active = True
        self.sync()

    def migrate(self):
        """Carry a page saved with the old five gestures over to operations."""
        settings = self.get_settings()
        if not migrate.needed(settings):
            return
        try:
            changes, cleaned = migrate.plan(DOMAINS[self.domain], settings,
                                            dict(self.get_event_assignments() or {}), self.is_dial)
            for name, op_id in changes:
                assigner = self.event_manager.get_event_assigner_by_id(op_id) if op_id else None
                self.set_event_assignment(Input.EventFromStringName(name), assigner)
            self.set_settings(cleaned)
        except (ValueError, KeyError, AttributeError):
            # Not marked as done, so it is tried again the next time the page loads.
            logging.getLogger("manifold").exception("Could not migrate gesture settings")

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
        style = self.style()
        self.show_peak = style["show_peak"]
        self.latch_enabled = style["latch"]
        meter = ""
        if DOMAINS[self.domain].meter and not self.monitoring and style.get("meter", self.meter_default()) is True:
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
        self.remember_label(snapshot)
        if self.on_card:
            self.on_card(snapshot)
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

    def operate(self, op):
        if not self.visible() or not self.slot:
            return
        if op.action == "reset-clip":
            self.latched = False
            self.clip_until = 0
            return
        if op.action == "cycle":
            settings = self.get_settings()
            targets = settings.get("targets", [])
            if targets:
                settings["index"] = (settings.get("index", 0) + 1) % len(targets)
                self.set_settings(settings)
                self.sync()
            return
        if op.action in LOCAL:
            return
        self.perform(self.slot, self.current, op.action, op.direction)

    def perform(self, slot, snapshot, action, direction, prefix=""):
        settings = self.style()
        if self.is_dial and direction:
            if not snapshot or self.pending_status:
                return
            level = snapshot.get("level", snapshot.get("card", {}).get("progress"))
            if action in ("audio-set-level", "balance-adjust") and (
                    (direction > 0 and level == 1000) or
                    (direction < 0 and level == 0)):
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
                step = Decimal(str(settings["step"])) * scale
                if not 1 <= step <= offer["limits"]["max"] or int(step) != step:
                    raise ValueError()
                argument = int(step) * (-1 if direction < 0 else 1)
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
                     settings.get("icon"), self.pixels, message, ready, settings["icons"],
                     settings["title_size"], settings["height"], settings["volume_fill"],
                     settings["radius"], settings["border"], settings["inset"],
                     settings["peak_width"], settings.get("background", ""),
                     settings.get("activity", ""), settings.get("peak_colour", ""),
                     prefs.plugin_font(self.plugin_base), settings.get("left_colour", ""),
                     settings.get("right_colour", ""), settings.get("handle_colour", ""),
                     settings["ticks"], settings["side_labels"],
                     settings.get("left_icon", ""), settings.get("right_icon", ""),
                     prefs.plugin_font(self.plugin_base, "info_font"))
        if self.last != signature:
            self.dial_base = dial.header(*signature)
            image = dial.paint(self.dial_base, self.bar)
            self.set_media(image=image)
            self.publish(image)
            self.last = signature

    def style(self):
        """Every look setting as it applies now: defaults, the plugin page, this
        action, then the active target's own overrides (prefs.py)."""
        settings = self.get_settings()
        target = self.active_target()
        layers = [prefs.plugin_layer(self.plugin_base), settings]
        if target:
            # `meter` was once saved on the target itself rather than under appearance.
            layers += [{"meter": target.get("meter")}, target.get("appearance", {})]
        return prefs.effective(*layers)

    appearance = style

    def publish(self, image):
        """Keep what was drawn, and show it on a settings page if one is open.
        Meter frames are not published: only a change to the tile itself is."""
        self.shown = image
        if self.preview:
            self.preview(image)

    def remember_label(self, snapshot):
        """Save the daemon's name for the active target when it has none yet, so
        a page can list targets by name without binding each of them."""
        title = (snapshot.get("card") or {}).get("title")
        settings = self.get_settings()
        targets = settings.get("targets", [])
        if title and targets:
            target = targets[settings.get("index", 0) % len(targets)]
            if not target.get("label") and not self.monitoring and not getattr(self, "volume_mode", False):
                target["label"] = title
                self.set_settings(settings)

    def meter_default(self):
        """Outputs meter on a dial unless told otherwise; nothing else does."""
        return self.is_dial and self.domain == "outputs"

    def restyle(self):
        """A setting changed on a page: redraw now, and rebind if a meter flipped."""
        if not self.active:
            return
        self.sync()
        if self.visible():
            self.draw()

    def linked_changed(self):
        """A target's monitor stream or bus was set or cleared on its page."""
        self.sync()

    def draw(self, message=None):
        settings = self.style()
        if self.is_dial:
            self.draw_dial(settings, message)
            return
        card = self.current.get("card", {})
        if self.current.get("status") != "Ready":
            message = message or self.current.get("status", "Offline")
        title = "Monitor" if self.monitoring else settings.get("name") or self.active_target().get("name") or card.get("title", "")
        details = card.get("details", [])
        detail = " · ".join(details)
        if self.domain == "balance" and card.get("progress") is not None:
            offset = (card["progress"] - 500) / 5
            detail = "Centred" if not offset else f"{abs(offset):g}% {'right' if offset > 0 else 'left'}"
        colour = settings.get("colour") or "#52dfbf"
        icon = settings.get("icon") or card.get("glyph", "")
        face = prefs.plugin_font(self.plugin_base)
        signature = (message, title, detail, colour, icon, card.get("progress"), self.pixels, self.bar, face)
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
            font = dial.font(size, True, face)
            text = text[:32]
            while text and draw.textlength(text, font=font) > 136:
                text = text[:-1]
            draw.text((72, y), text, fill="white", font=font, anchor="mm")
        progress = card.get("progress")
        if self.domain == "balance" and progress is not None and self.current.get("status") == "Ready":
            # Centre-out like the dial: a slim track, a fill from the middle, a tall pill.
            lean = 4 + 136 * progress / 1000
            draw.rounded_rectangle((4, 133, 139, 139), 3, fill="#2b2542")
            draw.line((72, 130, 72, 142), fill="#8c84a8")
            draw.rectangle((min(lean, 72), 134, max(lean, 72), 138), fill=colour)
            draw.rounded_rectangle((lean - 4, 127, lean + 4, 143), 4, fill="#f5f8ff")
        elif progress:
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
        self.publish(image)
        self.last = signature

    def get_config_rows(self):
        return config.build(self)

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

    def operate(self, op):
        if not self.visible():
            return
        if op.action == "monitor":
            if not self.active_target().get("monitor"):
                self.flash("Choose stream")
                return
            if self.monitoring:
                self.end_monitor()
            else:
                self.monitoring = True
            self.sync()
        elif op.action == "cycle" and self.monitoring:
            self.end_monitor()
            self.sync()
            return
        else:
            super().operate(op)
        if self.monitoring:
            if self.monitor_timer:
                GLib.source_remove(self.monitor_timer)

            def expire():
                self.monitor_timer = None
                self.monitoring = False
                self.sync()
                return False
            self.monitor_timer = GLib.timeout_add(5000, expire)

    def linked_changed(self):
        self.end_monitor()
        self.sync()


class Balance(SurfaceAction):
    domain = "balance"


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

    def operate(self, op):
        if not self.visible():
            return
        action, direction = op.action, op.direction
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
                direction = -1 if action == "player-previous" else 1
                action = "bus-level"
        if action not in ("bus-level", "bus-mute"):
            return super().operate(op)
        if (not self.bus_slot or not self.bus_state or self.bus_state.get("status") != "Ready"
                or self.bus_slot.selector != self.active_target().get("bus")):
            self.flash("Bus unavailable")
            return
        name = self.bus_state["card"]["title"]
        command = "audio-set-level" if action == "bus-level" else "output-mute"
        self.perform(self.bus_slot, self.bus_state, command, direction, "Bus " + name[:6] + " ")

    domain = "players"


class LastPlayer(Player):
    domain = "last-player"


class Metric(SurfaceAction):
    domain = "metrics"

    def migrate(self):
        # A reused key may retain an explicit null owner. The host uses
        # setdefault on insertion and then silently drops set_media calls.
        # Repair only a new sole action. Respect later manual choices.
        if self.is_dial or self.get_settings() or not self.get_is_present():
            return
        state = self.get_state()
        if state is None or self.has_custom_user_asset():
            return
        manager = state.action_permission_manager
        if (manager.get_image_control_index() is None
                and self.page.get_all_actions_for_input(self.input_ident, self.state) == [self]):
            manager.set_image_control_index(0, reload_pages=False)

    def tile_size(self):
        get_size = getattr(self.get_input(), "get_image_size", None)
        size = get_size() if get_size else None
        if (isinstance(size, (tuple, list)) and len(size) == 2
                and all(isinstance(n, int) and 32 <= n <= 2048 for n in size)):
            return tuple(size)
        return (200, 100) if self.is_dial else (144, 144)

    def release(self):
        self.plot = metric.Plot()
        super().release()

    def draw(self, message=None):
        if not hasattr(self, "plot"):
            self.plot = metric.Plot()
        style = self.style()
        target = self.active_target()
        card = self.current.get("card", {})
        title = (style.get("name") or target.get("name") or card.get("title")
                 or target.get("label") or "System")
        if self.current.get("status") != "Ready":
            message = message or self.current.get("status", "Offline")
        sample = self.current.get("measure", {})
        if sample.get("process") and not style.get("name"):
            title = sample["process"]
        image = self.plot.render(self.is_dial, title, sample, style, message,
                                 prefs.plugin_font(self.plugin_base), self.tile_size())
        self.set_media(image=image)
        self.publish(image)


ACTIONS = {"metrics": Metric, "outputs": Output, "inputs": Microphone, "players": Player,
           "last-player": LastPlayer, "balance": Balance}


class ManifoldPlugin(PluginBase):
    def __init__(self):
        super().__init__()
        self.register()
        self.has_plugin_settings = True
        self.actions = weakref.WeakSet()
        self.bridge = Bridge(dispatch)
        # One action per row of the domain table: adding a family of controls
        # is adding rows there and, if it has a new kind of card, a style.
        for domain in DOMAINS.values():
            self.add_action_holder(ActionHolder(
                plugin_base=self, action_core=ACTIONS[domain.key], action_id_suffix=domain.key,
                action_name=domain.title,
                action_support={Input.Key: ActionInputSupport.UNTESTED,
                                Input.Dial: ActionInputSupport.UNTESTED,
                                Input.Touchscreen: ActionInputSupport.UNSUPPORTED}))

    def get_settings_area(self):
        return config.plugin_area(self)

    def restyle(self):
        """A plugin default changed: every action that is up redraws."""
        for action in list(self.actions):
            dispatch(action.restyle)

    def on_uninstall(self):
        self.bridge.close()
        super().on_uninstall()
