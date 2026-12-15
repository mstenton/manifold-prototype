"""Exercise the host callbacks without installing or importing StreamController."""
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "frontends"))


class Action:
    def __init__(self):
        self.state = 1
        self.input_ident = "test"
        self.page = MagicMock()
        deck = self.page.deck_controller
        deck.screen_saver.showing = False
        deck.get_page_for_input.return_value = self.page
        self.plugin_base = Mock()
        self.settings = {}
        self.assignments = []
        self.saved_events = {}
        self.set_media = Mock()

    def get_input(self):
        return SimpleNamespace(state=self.state)

    def get_is_present(self):
        return True

    def get_settings(self):
        return self.settings.copy()

    def set_settings(self, settings):
        self.settings = settings

    def add_event_assigner(self, assignment):
        self.assignments.append(assignment)

    @property
    def event_manager(self):
        return SimpleNamespace(get_event_assigner_by_id=lambda id: next(
            a for a in self.assignments if a.id == id))

    def get_event_assignments(self):
        return dict(self.saved_events)

    def set_event_assignment(self, event, assigner):
        self.saved_events[event] = assigner.id if assigner else None


modules = {"gi.repository": MagicMock(), "src.backend.DeckManagement.InputIdentifier": MagicMock()}
for name in ["PluginBase", "ActionCore", "ActionHolder", "ActionInputSupport", "EventAssigner"]:
    modules["src.backend.PluginManager." + name] = MagicMock(**{name: {
        "ActionCore": Action, "PluginBase": object, "EventAssigner": SimpleNamespace
    }.get(name, MagicMock())})
modules["src.backend.DeckManagement.InputIdentifier"].Input.EventFromStringName = lambda name: name
with patch.dict(sys.modules, modules):
    from streamcontroller import main


def op(domain, id):
    return next(o for o in main.DOMAINS[domain].ops if o.id == id)


class Frontend(unittest.TestCase):
    def setUp(self):
        main.GLib.idle_add.side_effect = lambda fn: fn()
        self.action = main.Output()
        self.action.settings = {"targets": [{"selector": "alpha"}, {"selector": "beta"}]}
        self.action.bridge.show.side_effect = lambda s, cb, domain, meter: SimpleNamespace(selector=s, meter=meter, sample=None)
        self.action.on_ready()

    def test_metric_key_uses_host_resolution_and_only_claims_unowned_new_keys(self):
        a = main.Metric()
        a.is_dial = False
        manager = MagicMock()
        manager.get_image_control_index.return_value = None
        a.get_state = lambda: SimpleNamespace(action_permission_manager=manager)
        a.has_custom_user_asset = lambda: False
        a.page.get_all_actions_for_input.return_value = [a]
        a.migrate()
        manager.set_image_control_index.assert_called_once_with(0, reload_pages=False)
        manager.set_image_control_index.reset_mock()
        a.page.get_all_actions_for_input.return_value = [a, self.action]
        a.migrate()
        a.page.get_all_actions_for_input.return_value = [a]
        a.has_custom_user_asset = lambda: True
        a.migrate()
        manager.set_image_control_index.assert_not_called()
        a.settings = {"graph": True, "graph_opacity": 25, "graph_smooth": True}
        for size in (72, 80, 96, 120, 144):
            a.get_input = lambda: SimpleNamespace(get_image_size=lambda: (size, size))
            for n in (0, 500, 1000):
                a.current = {"status":"Ready", "card":{"title":"CPU usage"},
                             "measure":{"value":n, "maximum":1000, "timestamp":n,
                                        "unit":"permille", "status":"ok"}}
                a.draw()
            self.assertEqual(a.set_media.call_args.kwargs["image"].size, (size, size))

    def test_metric_samples_are_per_binding_and_gaps_are_not_zero(self):
        a = main.Metric()
        a.settings = {"graph": True, "targets": [{"selector": {"domain": "metrics", "key": "m"}}]}
        a.bridge.show.side_effect = lambda s, cb, domain, meter: SimpleNamespace(selector=s, meter=meter)
        a.on_ready()
        for wide in (True, False):
            a.is_dial = wide
            for stamp, value in enumerate([1, None, 0], 1):
                sample = {"status": "unavailable"} if value is None else {
                    "status": "ok", "timestamp": stamp, "unit": "B", "maximum": 10, "value": value}
                a.changed(a.slot, {"status": "Ready", "card": {"title": "Memory"}, "measure": sample}, None)
                a.draw()
            self.assertEqual(list(a.plot.samples), [1, None, 0])
            self.assertEqual(a.shown.size, (200, 100) if wide else (144, 144))
            a.release()
            self.assertFalse(a.plot.samples)
            a.sync()

    def test_a_balance_key_draws_its_bar_from_the_centre(self):
        a = main.Balance()
        a.settings = {"targets": [{"selector": "pair"}]}
        a.bridge.show.side_effect = lambda s, cb, domain, meter: SimpleNamespace(selector=s, meter=meter, sample=None)
        a.on_ready()
        a.is_dial = False
        images = []
        for progress in (500, 100, 900):
            a.last = None
            a.changed(a.slot, {"status": "Ready", "card": {"title": "Mix", "progress": progress,
                                                            "details": ["In sync"]}}, None)
            images.append(a.set_media.call_args.kwargs["image"])
        # Left of centre and right of centre differ, and the middle draws its tick.
        self.assertNotEqual(images[1].tobytes(), images[2].tobytes())
        self.assertEqual(images[1].getpixel((72, 131)), (140, 132, 168))   # the centre tick
        self.assertEqual(images[0].getpixel((72, 131)), (245, 248, 255))   # the handle sits on it

    def test_hidden_cached_page_releases_without_a_host_tick(self):
        a = self.action
        slot = a.slot
        delay, check = main.GLib.timeout_add.call_args.args
        self.assertEqual(delay, 200)
        self.assertTrue(check())
        a.page.deck_controller.get_page_for_input.return_value = object()
        self.assertFalse(check())
        a.bridge.hide.assert_called_once_with(slot)
        self.assertIsNone(a.slot)
        self.assertIsNone(a.visibility_timer)

    def test_fractional_steps_custom_gesture_and_hidden_page(self):
        a = self.action
        a.settings.update(step=0.125, colour="#00ff00", icon="M")
        snapshot = {"status": "Ready", "card": {"title": "One", "progress": 450},
                    "actions": [{"id": name, "schema": schema, "reason": None, "label": "Do", "limits": {"scale": 1000, "max": 100000}}
                                for name, schema in [("audio-set-level", "delta"), ("output-mute", "none")]]}
        a.changed(a.slot, snapshot, None)
        count = a.set_media.call_count
        a.changed(a.slot, snapshot, None)
        self.assertEqual(a.set_media.call_count, count)
        a.operate(op("outputs", "volume-down"))
        a.bridge.invoke.assert_called_with(a.slot, "audio-set-level", -125)
        a.operate(op("outputs", "mute-dial"))
        a.bridge.invoke.assert_called_with(a.slot, "output-mute", None)
        a.page.deck_controller.screen_saver.showing = True
        a.on_tick()
        self.assertIsNone(a.slot)
        a.operate(op("outputs", "volume-down"))
        self.assertEqual(a.bridge.invoke.call_count, 2)

    def test_explicit_bus_is_independent_of_transport(self):
        a = main.Player()
        a.settings = {"targets":[{"selector":"player","bus":"mix"}]}
        a.bridge.show.side_effect = lambda s, cb, domain, meter="": SimpleNamespace(selector=s)
        a.on_ready()
        a.changed(a.slot, {"status":"Ready","actions":[{"id":"play-pause","schema":"none",
                  "label":"Play","reason":None}]},None)
        a.bus_changed(a.bus_slot, {"status":"Ready","card":{"title":"Mix"},
                      "actions":[{"id":"audio-set-level","schema":"delta","reason":None,
                                  "limits":{"scale":1000,"max":100000}}]}, None)
        a.operate(op("players", "bus-down"))
        a.bridge.invoke.assert_called_once_with(a.bus_slot,"audio-set-level",-2500)
        a.operate(op("players", "bus-mode"))
        self.assertTrue(a.volume_mode)
        a.operate(op("players", "next-track"))
        a.bridge.invoke.assert_called_with(a.bus_slot,"audio-set-level",2500)
        delay, expire = main.GLib.timeout_add.call_args_list[-2].args
        self.assertEqual(delay, 5000)
        expire()
        self.assertFalse(a.volume_mode)
        a.bus_changed(a.bus_slot,{"status":"Missing"},None)
        a.operate(op("players", "bus-down"))
        self.assertEqual(a.bridge.invoke.call_count,2)
        a.operate(op("players", "play-pause-key"))
        a.bridge.invoke.assert_called_with(a.slot,"play-pause",None)
        a.on_disconnect()
        self.assertIsNone(a.bus_slot)

    def test_dial_uses_full_lcd_and_reuses_its_header(self):
        a = self.action
        a.is_dial = True
        a.sync()
        self.assertEqual(a.slot.meter, "meter")
        a.changed(a.slot, {"status":"Ready","card":{"title":"Speakers"},"level":750}, None)
        first = a.set_media.call_args.kwargs["image"]
        self.assertEqual(first.size, (200, 100))
        a.slot.sample = (710,920,False)
        with patch.object(main.dial,"header",side_effect=AssertionError("rebuilt header")):
            a.update_meter()
            next_image = a.set_media.call_args.kwargs["image"]
            self.assertEqual(first.crop((0,0,200,74)).tobytes(),next_image.crop((0,0,200,74)).tobytes())
            self.assertNotEqual(first.tobytes(),next_image.tobytes())
            for _ in range(30):
                a.update_meter()
            count = a.set_media.call_count
            a.update_meter()
            self.assertEqual(count,a.set_media.call_count)

    def test_dial_limit_and_target_transition(self):
        a = self.action
        a.is_dial = True
        a.settings["targets"][0]["appearance"] = {"name":"Mix A", "step":"5"}
        a.sync()
        full = {"status":"Ready","card":{"progress":1000},"actions":[]}
        a.changed(a.slot, full, None)
        self.assertEqual(a.appearance()["name"], "Mix A")
        count = a.set_media.call_count
        a.operate(op("outputs", "volume-up"))
        a.bridge.invoke.assert_not_called()
        a.operate(op("outputs", "next-target"))
        self.assertNotIn("name", a.appearance())
        a.changed(a.slot, {"status":"ReadRequired"}, None)
        a.operate(op("outputs", "volume-down"))
        self.assertEqual(a.set_media.call_count, count)
        a.changed(a.slot, full, None)
        self.assertIsNone(a.pending_status)
        self.assertEqual(a.set_media.call_count, count+1)

    def test_dial_peak_decays_and_clip_expires(self):
        a = self.action
        a.is_dial = True
        a.sync()
        a.changed(a.slot, {"status":"Ready","level":1000}, None)
        with patch.object(main.time, "monotonic", side_effect=[1, 1.2, 1.35, 1.7]):
            a.slot.sample = (800,1000,True)
            a.update_meter()
            a.slot.sample = (0,0,False)
            a.update_meter()
            self.assertEqual(a.bar[2:], (184, True))
            a.update_meter()
            self.assertTrue(0 < a.bar[2] < 184)
            self.assertTrue(a.bar[3])
            a.update_meter()
            self.assertFalse(a.bar[3])

    def test_meter_containment_hold_reset_and_release(self):
        a = self.action
        a.settings["targets"][0]["meter"] = True
        a.settings.update(latch=True)
        a.sync()
        self.assertEqual(a.slot.meter, "meter")
        a.changed(a.slot, {"status":"Ready","level":500}, None)
        a.slot.sample = (800,1000,True)
        a.update_meter()
        self.assertEqual(a.bar, (68,19,68,True))
        a.slot.sample = (0,0,False)
        a.update_meter()
        self.assertEqual(a.bar[2:], (68,True))
        a.operate(op("outputs", "reset-clip"))
        a.hold = 0
        a.update_meter()
        self.assertEqual(a.bar[2:], (0,False))
        a.slot.sample = None
        a.update_meter()
        self.assertIsNone(a.bar)
        a.operate(op("outputs", "next-target"))
        self.assertFalse(a.slot.meter)
        self.assertIsNone(a.meter_timer)

    def test_monitor_idle_return_and_mute_are_parameter_specific(self):
        a = main.Microphone()
        a.settings = {"targets": [{"selector": "mic", "monitor": "stream"}]}
        a.bridge.show.side_effect = lambda s, cb, domain, meter: SimpleNamespace(selector=s, meter=meter, sample=None)
        a.on_ready()
        a.operate(op("inputs", "monitor"))
        self.assertEqual(a.slot.selector, "stream")
        a.changed(a.slot, {"status":"Ready", "actions":[{"id":"output-mute","reason":None,
                   "schema":"none","label":"Mute"}]}, None)
        a.operate(op("inputs", "mute-dial"))
        a.bridge.invoke.assert_called_with(a.slot, "output-mute", None)
        delay, expire = main.GLib.timeout_add.call_args.args
        self.assertEqual(delay, 5000)
        expire()
        self.assertEqual(a.slot.selector, "mic")
        a.operate(op("inputs", "monitor"))
        a.on_disconnect()
        self.assertFalse(a.monitoring)
        self.assertIsNone(a.monitor_timer)

    def test_page_copy_cycle_artwork_and_disposal(self):
        a = self.action
        previous = a.slot
        a.operate(op("outputs", "next-target"))
        self.assertEqual(a.slot.selector, "beta")
        a.bridge.hide.assert_called_with(previous)
        a.changed(a.slot, {"status": "Ready", "card": {"title": "Two"}}, bytes(16384))
        image = a.set_media.call_args.kwargs["image"]
        self.assertEqual(image.size, (144, 144))
        count = a.set_media.call_count
        a.changed(previous, {"status": "Offline"}, None)
        self.assertEqual(a.set_media.call_count, count)
        a.on_disconnect()
        self.assertIsNone(a.slot)
        self.assertEqual(a.settings["index"], 1)


class Migration(unittest.TestCase):
    """Pages saved with the old five gestures keep doing what they did."""

    def plan(self, domain, settings, assignments, dial=True):
        return main.migrate.plan(main.DOMAINS[domain], settings, assignments, dial)

    def test_an_untouched_dial_needs_no_overrides(self):
        changes, cleaned = self.plan("outputs", {"targets": []}, {})
        self.assertEqual(changes, [])
        self.assertEqual(cleaned, {"targets": [], "gestures": 2})

    def test_the_swapped_touch_and_press_on_a_real_page_survive(self):
        # Copied from the saved Default.json: touch runs the old "press", a dial
        # press runs the old "touch".
        saved = {"Dial Touchscreen Short Press": "press", "Dial Down": "touch"}
        changes, _ = self.plan("outputs", {}, saved)
        self.assertEqual(sorted(changes), [("Dial Down", "next-target"),
                                           ("Dial Touchscreen Short Press", "mute-dial")])

    def test_a_gesture_the_action_remapped_follows_its_event(self):
        settings = {"press": "bus-mode", "left": "bus-level", "touch": "play-pause", "key": "player-next"}
        changes, cleaned = self.plan("players", settings, {})
        self.assertEqual(sorted(changes), [("Dial Down", "bus-mode"), ("Dial Touchscreen Short Press", "play-pause-dial"),
                                           ("Dial Turn CCW", "bus-down")])
        self.assertEqual(cleaned, {"gestures": 2})
        changes, _ = self.plan("players", settings, {}, dial=False)
        self.assertEqual(changes, [("Key Down", "next-track")])

    def test_unassigned_and_already_migrated_events_are_left_alone(self):
        saved = {"Dial Down": None, "Dial Turn CW": "volume-down"}
        changes, _ = self.plan("outputs", {}, saved)
        self.assertEqual(changes, [])

    def test_an_action_that_no_longer_exists_unassigns_its_event(self):
        changes, _ = self.plan("outputs", {"press": "gone"}, {})
        self.assertEqual(changes, [("Dial Down", None)])

    def test_a_key_mute_stays_a_key_mute(self):
        changes, _ = self.plan("outputs", {"key": "output-mute"}, {"Key Down": "key"}, dial=False)
        self.assertEqual(changes, [("Key Down", "mute-key")])

    def test_ready_applies_it_once_through_the_host(self):
        a = main.Output()
        a.settings = {"press": "cycle", "targets": []}
        a.saved_events = {"Dial Touchscreen Short Press": "press"}
        a.is_dial = True
        a.on_ready()
        self.assertEqual(a.saved_events, {"Dial Touchscreen Short Press": "next-target",
                                          "Dial Down": "next-target"})
        self.assertEqual(a.settings["gestures"], 2)
        self.assertNotIn("press", a.settings)
        a.saved_events = {"Dial Down": "volume-up"}
        a.on_ready()
        self.assertEqual(a.saved_events, {"Dial Down": "volume-up"})   # not migrated twice


if __name__ == "__main__":
    unittest.main()
