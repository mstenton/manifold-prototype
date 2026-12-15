"""The settings pages, built from real GTK and Adwaita widgets.

The host (StreamController) is replaced by small stand-ins for the three things
the pages touch: the input identifiers, its asset picker, and the action and
plugin settings stores. Nothing is installed and no device is opened.
"""
import copy
import sys
import tempfile
import unittest
from pathlib import Path
from types import ModuleType, SimpleNamespace
from unittest.mock import MagicMock, patch

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gtk  # noqa: E402
from PIL import Image  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "frontends"))

pick = {"path": None}
host = ModuleType("globals")
host.app = SimpleNamespace(let_user_select_asset=lambda default, callback: callback(pick["path"]))
modules = {"globals": host,
           "src.backend.DeckManagement.InputIdentifier": MagicMock()}
with patch.dict(sys.modules, modules):
    from streamcontroller import config, prefs, ui
    from streamcontroller.domains import DOMAINS, EVENTS

Adw.init()
FOUND = [("Speakers", {"key": "a"}), ("Headphones", {"key": "b"})]


class Bridge:
    def __init__(self):
        self.asked = []

    def discover(self, domain, callback, fresh=False):
        self.asked.append((domain, fresh))
        callback(list(FOUND))

    def titles(self, domain, callback):
        callback(["Chat", "Game", "Music"])

    def pair(self, left, right, callback):
        self.paired = (left, right)
        FOUND.append((f"{left} \u2194 {right}", {"key": "new"}))
        callback(True, f"{left} \u2194 {right}")

    def forget(self, selector, callback):
        self.forgotten = selector
        callback(True, "Forgotten")


class Plugin:
    def __init__(self):
        self.settings = {}
        self.restyled = 0
        self.bridge = SimpleNamespace(summary=lambda: {
            "connected": True, "protocol": 1, "features": ("meter",), "bindings": 2, "meters": 1})

    def get_settings(self):
        return copy.deepcopy(self.settings)

    def set_settings(self, settings):
        self.settings = copy.deepcopy(settings)

    def restyle(self):
        self.restyled += 1


class Events:
    """Stands in for the host's event manager: event -> assigner."""

    def __init__(self, domain):
        self.assigners = {op.id: SimpleNamespace(id=op.id) for op in DOMAINS[domain].ops}
        self.map = {EVENTS[op.event](): self.assigners[op.id] for op in DOMAINS[domain].ops if op.event}

    def get_event_map(self):
        return dict(self.map)

    def get_event_assigner_by_id(self, id):
        return self.assigners.get(id)


class Action:
    is_dial = True

    def set_event_assignment(self, event, assigner):
        self.event_manager.map[event] = assigner
        self.assigned.append((event, assigner and assigner.id))

    def __init__(self, domain="outputs"):
        self.domain = domain
        self.settings = {}
        self.bridge = Bridge()
        self.plugin_base = Plugin()
        self.synced = self.restyled = 0
        self.event_manager = Events(domain)
        self.assigned = []

    def get_settings(self):
        return copy.deepcopy(self.settings)

    def set_settings(self, settings):
        self.settings = copy.deepcopy(settings)

    def sync(self):
        self.synced += 1

    def restyle(self):
        self.restyled += 1

    def linked_changed(self):
        self.sync()

    def meter_default(self):
        return self.is_dial and self.domain == "outputs"


def titles(rows):
    return [r.get_title() for r in rows]


class Pages(unittest.TestCase):
    def setUp(self):
        # The pages import the host's picker when it is used, not at import.
        patcher = patch.dict(sys.modules, {"globals": host})
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_every_action_gets_the_same_sections_in_the_same_order(self):
        for key, domain in DOMAINS.items():
            for dial in (True, False):
                action = Action(key)
                action.is_dial = dial
                rows = config.build(action)
                self.assertEqual(titles(rows), (["Preview"] if dial or key == "metrics" else []) + [
                    "Target", "Customise", "Appearance", "Colours", "Controls"], (key, dial))

    def test_metric_browsing_does_not_bind(self):
        action = Action("metrics")
        action.bridge.metric_groups = {"a": ("CPU", "CPU"), "b": ("GPU", "GPU")}
        targets = config.Targets(action, config.ActionScope(action))
        targets.categories.set_selected(2)
        self.assertEqual(targets.available, [FOUND[1]])
        self.assertFalse(targets.saved())
        self.assertFalse(targets.devices.get_visible())

    def test_each_gesture_can_be_given_an_operation_and_shows_the_current_one(self):
        action = Action("outputs")
        rows = {r.get_title(): r for r in config.gesture_rows(action, DOMAINS["outputs"])}
        self.assertEqual(list(rows), ["Turn right", "Turn left", "Press dial", "Touch", "Hold touch"])
        self.assertEqual(rows["Turn right"].get_selected_item().get_string(), "Volume up")
        self.assertEqual(rows["Hold touch"].get_selected_item().get_string(), "Nothing")
        labels = [rows["Press dial"].get_model().get_string(i)
                  for i in range(rows["Press dial"].get_model().get_n_items())]
        rows["Press dial"].set_selected(labels.index("Next target"))
        self.assertEqual(action.assigned[-1][1], "next-target")
        rows["Press dial"].set_selected(0)
        self.assertEqual(action.assigned[-1][1], None)
        self.assertEqual(len(action.assigned), 2)             # no echo from filling the lists
        action.is_dial = False
        self.assertEqual([r.get_title() for r in config.gesture_rows(action, DOMAINS["outputs"])],
                         ["Press key"])

    def test_a_target_discovery_cannot_find_is_marked_and_a_pair_shows_its_devices(self):
        action = Action("balance")
        action.settings["targets"] = [{"selector": {"key": "a"}, "label": "Mix"},
                                      {"selector": {"key": "gone"}, "label": "Old"}]
        targets = config.Targets(action, config.ActionScope(action))
        self.assertEqual(targets.names(), ["Mix", "Old · not found"])
        action.on_card({"card": {"details": ["In sync", "Left Chat · Right Game"]}})
        self.assertEqual(targets.active.get_subtitle(), "Left Chat · Right Game")

    def test_a_pair_is_made_from_two_outputs_added_and_forgotten_in_two_steps(self):
        found = list(FOUND)
        self.addCleanup(lambda: FOUND.__setitem__(slice(None), found))
        action = Action("balance")
        targets = config.Targets(action, config.ActionScope(action))
        self.assertEqual([targets.left.get_selected_item().get_string(),
                          targets.right.get_selected_item().get_string()], ["Chat", "Game"])
        targets.right.set_selected(0)
        targets.make.emit("clicked")                               # the same output twice
        self.assertFalse(hasattr(action.bridge, "paired"))
        targets.right.set_selected(2)
        targets.make.emit("clicked")
        self.assertEqual(action.bridge.paired, ("Chat", "Music"))
        self.assertEqual([t["label"] for t in action.settings["targets"]], ["Chat \u2194 Music"])
        targets.forget_button.emit("clicked")                      # first press only arms it
        self.assertFalse(hasattr(action.bridge, "forgotten"))
        targets.forget_button.emit("clicked")
        self.assertEqual(action.bridge.forgotten, {"key": "new"})
        self.assertEqual(action.settings["targets"], [])

    def test_targets_saved_without_a_name_get_one_from_discovery_or_a_number(self):
        action = Action()
        action.settings["targets"] = [{"selector": {"key": "a"}}, {"selector": {"key": "zzz"}}]
        config.Targets(action, config.ActionScope(action))
        names = [t.get("label") for t in action.settings["targets"]]
        self.assertEqual(names[0], FOUND[0][0])   # healed from discovery
        self.assertIsNone(names[1])                               # not found: left alone
        self.assertEqual(config.name_of({"selector": 1}, 1), "Target 2")
        self.assertEqual(config.name_of({"selector": 1, "name": "Old"}, 0), "Old")

    def test_a_target_is_found_added_ordered_and_removed_without_pressing_find(self):
        action = Action()
        targets = config.Targets(action, config.ActionScope(action))
        self.assertEqual(action.bridge.asked, [("outputs", False)])
        self.assertEqual(targets.pick.get_subtitle(), "2 available")
        self.assertFalse(targets.add_button.get_sensitive())      # nothing chosen yet
        self.assertFalse(targets.remove.get_sensitive())          # nothing to remove
        targets.pick.set_selected(1)
        self.assertTrue(targets.add_button.get_sensitive())
        targets.add_button.emit("clicked")
        targets.pick.set_selected(1)                               # Headphones is now first
        targets.add_button.emit("clicked")
        saved = action.settings["targets"]
        self.assertEqual([t["label"] for t in saved], ["Speakers", "Headphones"])
        self.assertEqual(action.settings["index"], 1)
        self.assertEqual(targets.pick.get_subtitle() or "", "2 available")
        self.assertFalse(targets.add_button.get_sensitive())      # both are taken
        self.assertFalse(targets.down.get_sensitive())            # last of two
        targets.up.emit("clicked")
        self.assertEqual([t["label"] for t in action.settings["targets"]], ["Headphones", "Speakers"])
        targets.remove.emit("clicked")
        self.assertEqual([t["label"] for t in action.settings["targets"]], ["Speakers"])
        self.assertTrue(action.synced and action.restyled)
        targets.refresh_button.emit("clicked")
        self.assertEqual(action.bridge.asked[-1], ("outputs", True))

    def test_the_target_cap_is_enforced(self):
        action = Action()
        action.settings = {"targets": [{"label": str(i), "selector": {"n": i}} for i in range(16)]}
        targets = config.Targets(action, config.ActionScope(action))
        targets.pick.set_selected(1)
        self.assertFalse(targets.add_button.get_sensitive())
        targets.add()
        self.assertEqual(len(action.settings["targets"]), 16)

    def test_scope_edits_one_layer_and_reset_removes_only_that_layer(self):
        action = Action()
        action.settings = {"step": 1.0, "targets": [
            {"label": "A", "selector": {"k": 1}}, {"label": "B", "selector": {"k": 2}}]}
        scope = config.ActionScope(action)
        self.assertEqual(scope.row.get_model().get_n_items(), 3)
        scope.write("step", 5.0)                                    # the whole action
        self.assertEqual(action.settings["step"], 5.0)
        scope.row.set_selected(2)                                   # target B
        self.assertEqual(scope.target, {"k": 2})
        self.assertEqual(scope.shown("step"), 5.0)                  # inherited
        self.assertIsNone(scope.own("step"))
        scope.write("step", 0.25)
        scope.write("meter", True)
        self.assertEqual(action.settings["targets"][1]["appearance"], {"step": 0.25, "meter": True})
        self.assertNotIn("appearance", action.settings["targets"][0])
        self.assertEqual(action.settings["step"], 5.0)
        scope.write("step", None)
        self.assertEqual(scope.shown("step"), 5.0)
        self.assertEqual(action.settings["targets"][1]["appearance"], {"meter": True})
        scope.row.set_selected(0)
        self.assertIsNone(scope.target)

    def test_a_meter_saved_on_the_target_by_an_older_version_is_still_read(self):
        action = Action()
        action.settings = {"targets": [{"label": "A", "selector": {"k": 1}, "meter": True}]}
        scope = config.ActionScope(action)
        scope.row.set_selected(1)
        self.assertTrue(scope.own("meter"))
        scope.write("meter", False)
        self.assertNotIn("meter", action.settings["targets"][0])
        self.assertIs(action.settings["targets"][0]["appearance"]["meter"], False)

    def test_removing_the_customised_target_returns_to_the_whole_action(self):
        action = Action()
        action.settings = {"targets": [{"label": "A", "selector": {"k": 1}}]}
        scope = config.ActionScope(action)
        scope.row.set_selected(1)
        action.settings["targets"] = []
        scope.rebuild()
        self.assertIsNone(scope.target)
        self.assertEqual(scope.row.get_selected(), 0)

    def test_an_icon_comes_from_the_host_picker_and_must_be_drawable(self):
        action = Action()
        action.settings = {"targets": [{"label": "A", "selector": {"k": 1}}]}
        scope = config.ActionScope(action)
        field = ui.picture("Icon", lambda: None, lambda: scope.write("icon", None))
        scope.add("icon", field)
        with tempfile.TemporaryDirectory() as folder:
            good = Path(folder, "mix.png")
            Image.new("RGBA", (64, 64), "red").save(good)
            bad = Path(folder, "notes.txt")
            bad.write_text("not an image")
            pick["path"] = str(bad)
            config.choose_icon(scope, field)
            self.assertNotIn("icon", action.settings)
            self.assertIn("Unsupported", field.row.get_subtitle())
            pick["path"] = str(good)
            config.choose_icon(scope, field)
            self.assertEqual(action.settings["icon"], str(good))
            self.assertEqual(field.row.get_subtitle(), "mix.png")
            self.assertTrue(field.reset.get_visible())
            pick["path"] = None                                     # the person cancelled
            config.choose_icon(scope, field)
            self.assertEqual(action.settings["icon"], str(good))
        field.reset.emit("clicked")
        self.assertNotIn("icon", action.settings)
        self.assertEqual(field.row.get_subtitle(), "Automatic")
        self.assertFalse(field.reset.get_visible())

    def test_fields_report_only_what_the_person_changed(self):
        seen = []
        spin = ui.spin("Step", "", 0.001, 100, 0.1, 3, seen.append)
        spin.show(2.5)
        self.assertEqual(seen, [])
        spin.row.set_value(4)
        self.assertEqual(seen, [4.0])
        colour = ui.colour("Colour", "", seen.append)
        colour.show("#336699")
        self.assertEqual(seen, [4.0])
        switch = ui.switch("On", "", seen.append)
        switch.show(True)
        switch.row.set_active(False)
        self.assertEqual(seen[-1], False)
        text = ui.text("Name", seen.append)
        text.show("Desk")
        self.assertEqual(seen[-1], False)

    def test_linked_choice_follows_the_active_target_when_clicked(self):
        action = Action("players")
        action.settings = {"index": 0, "targets": [
            {"label": "One", "selector": {"p": 1}}, {"label": "Two", "selector": {"p": 2}}]}
        scope = config.ActionScope(action)
        targets = config.Targets(action, scope)
        row = config.linked(action, targets, "Shared volume bus", "", "buses", "bus", "a bus")
        self.assertIn("Choose", row.get_model().get_string(0))
        row.set_selected(1)
        targets.active.set_selected(1)                              # Two becomes active afterwards
        use = [w for w in children(row) if isinstance(w, Gtk.Button) and w.get_label() == "Use"][0]
        use.emit("clicked")
        self.assertNotIn("bus", action.settings["targets"][0])      # not the stale one
        self.assertEqual(action.settings["targets"][1]["bus"], {"key": "a"})
        self.assertEqual(action.settings["targets"][1]["bus_label"], "Speakers")
        self.assertTrue(action.synced)

    def test_the_plugin_page_edits_defaults_and_reset_removes_them(self):
        plugin = Plugin()
        action = Action()
        action.plugin_base = plugin
        group = config.plugin_area(SimpleNamespace(
            get_settings=plugin.get_settings, set_settings=plugin.set_settings,
            restyle=plugin.restyle, bridge=plugin.bridge))
        self.assertIsInstance(group, Adw.PreferencesGroup)
        scope = config.PluginScope(plugin)
        scope.write("height", 26)
        scope.write("colour", "#aabbcc")
        self.assertEqual(plugin.settings, {"height": 26, "colour": "#aabbcc"})
        self.assertEqual(plugin.restyled, 2)
        style = prefs.effective(prefs.plugin_layer(plugin), {"height": 14})
        self.assertEqual((style["height"], style["colour"]), (14, "#aabbcc"))
        scope.clear(["height", "colour"])
        self.assertEqual(plugin.settings, {})

    def test_status_reads_the_bridge(self):
        lines = dict(config.summary(Plugin()))
        self.assertEqual(lines["Manifold"], "Connected")
        self.assertEqual(lines["Controls on screen"], "2")
        self.assertIn("meter", lines["Protocol"])


class Layers(unittest.TestCase):
    def test_a_layer_only_says_what_it_means_to_change(self):
        style = prefs.effective({"height": 20, "colour": "nonsense", "step": ""},
                                {"height": "bad", "radius": 99, "latch": "yes"},
                                {"colour": "#ABCDEF", "step": "0.125", "icons": False})
        self.assertEqual(style["height"], 20)           # a later invalid value is skipped
        self.assertEqual(style["radius"], prefs.DEFAULTS["radius"])
        self.assertIs(style["latch"], False)
        self.assertNotIn("colour", prefs.effective({"colour": "nonsense"}))
        self.assertEqual((style["colour"], style["step"], style["icons"]), ("#abcdef", 0.125, False))

    def test_a_dial_step_below_one_thousandth_of_a_percent_is_refused(self):
        self.assertEqual(prefs.effective({"step": 0.0001})["step"], prefs.DEFAULTS["step"])

    def test_a_chosen_font_sets_the_title_size_unless_one_is_set(self):
        plugin = Plugin()
        plugin.settings = {"font": {"family": "Sans", "size": 14, "weight": 700}}
        self.assertEqual(prefs.effective(prefs.plugin_layer(plugin))["title_size"], 14)
        plugin.settings["title_size"] = 12
        self.assertEqual(prefs.effective(prefs.plugin_layer(plugin))["title_size"], 12)

    def test_the_domain_table_is_the_only_list_of_actions(self):
        self.assertEqual(list(DOMAINS), ["metrics", "outputs", "inputs", "players", "last-player", "balance"])
        for domain in DOMAINS.values():
            ids = [o.id for o in domain.ops]
            self.assertEqual(len(ids), len(set(ids)), domain.key)
            self.assertTrue(domain.title.startswith(domain.family + " · "))


def children(widget):
    """All descendants of a widget, rows and suffixes included."""
    found, stack = [], [widget]
    while stack:
        node = stack.pop()
        child = node.get_first_child()
        while child:
            found.append(child)
            stack.append(child)
            child = child.get_next_sibling()
    return found


if __name__ == "__main__":
    unittest.main()
