"""No installed pages, bus or audio services are used by these tests."""
import json
from pathlib import Path
import runpy
import tempfile
import unittest

preview = runpy.run_path(str(Path(__file__).with_name("audio-preview")))


class PreviewTests(unittest.TestCase):
    def test_redaction_duplicates_and_read_only(self):
        target = {"key": "private-key", "configuration": {"version": 1, "bindings": [
            {"selection": {"version": 2, "properties": {
                "node.name": "private-node", "media.class": "Audio/Sink"}}}]}}
        action = {"id": "org_monolith_Audio::endpoint", "settings": {
            "output_targets": [target], "active_output_target": target["key"]}}
        with tempfile.TemporaryDirectory() as root:
            page = Path(root) / "private-page.json"
            page.write_text(json.dumps({"actions": [action, action]}))
            original = page.read_bytes()
            report = preview["inventory"](Path(root))
            self.assertEqual(original, page.read_bytes())
            self.assertNotIn("private", json.dumps(report))
            actions = report["pages"][0]["actions"]
            self.assertEqual(len(actions), 2)
            self.assertTrue(actions[0]["active_resolves"])
            self.assertEqual(actions[0]["ordered_targets"], [["exact node candidate"]])
            action["settings"]["output_targets"].append(target)
            self.assertIn("duplicate", preview["preview"](action)["status"])

    def test_unknown_and_missing_relationships(self):
        inspect = preview["inspect"]
        self.assertEqual(inspect("audio-input", {"version": 1, "audio_inputs": [{}]}),
                         ["missing or unsupported selector"] * 2)
        self.assertEqual(inspect("balance", {"version": 1, "balance_groups": [
            {"left": {"selection": {}}, "right": {"selection": {}}}]}),
                         ["overlapping or missing sides"])
        self.assertEqual(inspect("media", {"version": 1, "media_bindings": [
            {"selection": {"last_played": True, "identity": "player"}}]})[0],
                         "ambiguous player")
        self.assertEqual(inspect("endpoint", {"version": 3}), ["unsupported configuration"])


if __name__ == "__main__":
    unittest.main()
