"""Exercise the release boundary on a throwaway daemon without a Deck."""
from pathlib import Path
import signal
import time
import unittest
from system_preview import private, catalogue, preview, identity, migrate_page
from streamcontroller.client import Refused


class SystemSurface(unittest.TestCase):
    def setUp(self):
        self.daemon, self.client = self.enterContext(private())

    def test_preview_preserves_host_settings_and_fails_closed(self):
        items = list(catalogue(self.client))
        source = {"id": "org_monolith_Status::system-metric", "background": "retain",
                  "settings": {"metric_id": "memory.percent",
                               "metric_options": {"memory.percent": {"text": "amount"}}}}
        status, result = preview(source, items)
        self.assertEqual(status, "matched")
        self.assertEqual(result["background"], "retain")
        self.assertTrue(result["settings"]["targets"][0]["appearance"]["show_amount"])
        self.assertEqual(preview(source, items + items), ("ambiguous", None))
        self.assertEqual(preview(source, []), ("missing", None))
        self.assertIsNone(identity("gpu.0.usage"))
        self.assertIn("metric_id", source["settings"])

    def test_migration_is_idempotent_preserves_layout_and_respects_other_actions(self):
        empty = {"id": "org_monolith_Status::system-metric",
                 "settings": {"display_mode": "graph", "icon_layout": {"horizontal": -35},
                              "custom_graph": True, "graph_appearance": {"fill_opacity": 25}}}
        metric = {"id": "org_manifold_Surface::metrics"}
        page = {"keys": {"1x1": {"states": {
            "0": {"actions": [empty], "image-control-action": None},
            "1": {"actions": [metric, {"id": "other"}], "image-control-action": 1},
            "2": {"actions": [metric], "media": {"path": "user.png"}}}}}}
        migrated, counts = migrate_page(page, [], {})
        states = migrated["keys"]["1x1"]["states"]
        self.assertEqual(counts, {"unconfigured": 1, "image_owner": 1})
        self.assertEqual(states["0"]["image-control-action"], 0)
        settings = states["0"]["actions"][0]["settings"]
        self.assertEqual(settings["targets"], [])
        self.assertTrue(settings["graph"])
        self.assertEqual(settings["icon_dx"], -35)
        self.assertEqual(settings["graph_opacity"], 25)
        self.assertEqual(states["1"]["image-control-action"], 1)
        self.assertNotIn("image-control-action", states["2"])
        self.assertEqual(migrate_page(migrated, [], {}), (migrated, {}))

    def test_read_only_shared_memory(self):
        call = self.client.call
        self.assertIn("measure", self.client.features)
        items = list(catalogue(self.client))
        self.assertTrue(any(row["card"]["title"] == "Failed user units" for row in items))
        memory = next(i for i in items if i["card"]["title"] == "Memory usage")
        first = call("Bind", binding=1, candidate=memory["candidate"])
        second = call("Bind", binding=2, selector=first["selector"])
        for row in (first, second):
            self.assertFalse(row["actions"])
            call("Watch", binding=row["binding"], revision=row["revision"], fields=["card", "measure"])
        for _ in range(60):
            value = call("Read", binding=1, revision=first["revision"])["measure"]
            if value["status"] == "ok":
                break
            time.sleep(.05)
        self.assertEqual(value["status"], "ok")
        self.assertEqual(value["unit"], "B")
        self.assertLessEqual(value["value"], value["maximum"])
        call("Release", binding=1, revision=first["revision"])
        self.assertEqual(call("Read", binding=2, revision=second["revision"])["measure"]["status"], "ok")
        with self.assertRaises(Refused):
            call("Invoke", binding=2, revision=second["revision"], action="output-mute", argument=None)
        self.assertNotIn("source", value)
        # Only the worker belonging to our disposable child may be terminated.
        proc = Path("/proc") / str(self.daemon.pid)
        def child_ids():
            return [pid for path in (proc/"task").glob("*/children") for pid in path.read_text().split()]
        children = child_ids()
        worker = next(int(pid) for pid in children if
                      (Path("/proc") / pid / "comm").read_text().strip() == "manifold-system")
        import os
        handle = os.pidfd_open(worker)
        try:
            signal.pidfd_send_signal(handle, signal.SIGKILL)
        finally:
            os.close(handle)
        for _ in range(100):
            time.sleep(.05)
            current = call("Read", binding=2, revision=second["revision"])["measure"]
            children = child_ids()
            if (children and str(worker) not in children and
                    current.get("timestamp", 0) > value["timestamp"]):
                break
        else:
            self.fail("worker did not recover its shared lease")
        call("Release", binding=2, revision=second["revision"])


if __name__ == "__main__":
    unittest.main()
