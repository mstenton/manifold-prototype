"""Preview Status actions against an isolated local Manifold catalogue. No page writes."""
import argparse
from collections import Counter
from contextlib import contextmanager
from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "frontends"))
from streamcontroller.client import Client


@contextmanager
def private():
    with tempfile.TemporaryDirectory(prefix="mf-system-") as home, patch.dict(
            os.environ, HOME=home, XDG_RUNTIME_DIR=home, XDG_CONFIG_HOME=home,
            XDG_STATE_HOME=home, XDG_CACHE_HOME=home, XDG_DATA_HOME=home,
            DBUS_SESSION_BUS_ADDRESS="unix:path=" + home + "/bus",
            DBUS_SYSTEM_BUS_ADDRESS="unix:path=" + home + "/system-bus"):
        daemon = subprocess.Popen([ROOT / "target/debug/manifold-daemon"])
        try:
            for _ in range(200):
                if (Path(home) / "manifold/daemon.sock").exists():
                    break
                if daemon.poll() is not None:
                    raise RuntimeError("Private daemon failed to start")
                time.sleep(.025)
            client = Client()
            try:
                yield daemon, client
            finally:
                client.close()
        finally:
            daemon.terminate()
            daemon.wait(5)


def catalogue(client):
    token = None
    while True:
        page = client.call("Discover", domain="metrics", continuation=token)
        yield from page["items"]
        token = page.get("continuation")
        if not token:
            break


def actions(node):
    if isinstance(node, dict):
        if node.get("id") == "org_monolith_Status::system-metric":
            yield node
            return
        node = node.values()
    elif not isinstance(node, list):
        return
    for child in node:
        yield from actions(child)


def identity(metric):
    fixed = {"memory.percent": "system.memory", "swap.percent": "system.swap",
             "cpu.usage": "system.cpu", "uptime": "system.uptime"}
    if metric in fixed:
        return fixed[metric]
    if metric.startswith("gpu./sys/devices/"):
        path, _, kind = metric[len("gpu./sys/devices/"):].rpartition(".")
        family = {"usage": "gpu", "vram_percent": "vram", "gtt_percent": "gtt"}.get(kind)
        if path and family:
            return f"system.{family}:{path}"
    return None


def preview(record, items):
    saved = record.get("settings", {})
    metric = saved.get("metric_id")
    result = deepcopy(record)
    result["id"] = "org_manifold_Surface::metrics"
    result["settings"] = {"targets": []}
    if not metric:
        return "unconfigured", result
    stable = identity(metric)
    if not stable:
        return "unsupported", None
    key = hashlib.sha1(stable.encode(), usedforsecurity=False).hexdigest()
    matches = [row for row in items if row["selector"]["key"] == key]
    if len(matches) != 1:
        return ("missing" if not matches else "ambiguous"), None
    row = matches[0]
    options = saved.get("metric_options", {}).get(metric, {})
    appearance = {"graph": options.get("display_mode", saved.get("display_mode")) == "graph",
                  "show_amount": options.get("text") == "amount",
                  "show_total": options.get("text") == "amount_total"}
    for old, new in (("colour", "colour"), ("icon_path", "icon")):
        if saved.get(old):
            appearance[new] = saved[old]
    result["settings"]["targets"].append(
        {"selector": row["selector"], "label": row["card"]["title"], "appearance": appearance})
    return "matched", result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pages", type=Path, nargs="?",
                        default=Path.home()/".var/app/com.core447.StreamController/data/pages")
    pages = parser.parse_args().pages
    if not pages.is_dir():
        parser.error("Missing page directory")
    counts = Counter()
    with private() as (_, client):
        items = list(catalogue(client))
        for page in pages.glob("*.json"):
            for record in actions(json.loads(page.read_text())):
                status, proposed = preview(record, items)
                if status == "matched":
                    target = proposed["settings"]["targets"][0]
                    bound = client.call("Bind", binding=1, selector=target["selector"])
                    if bound["status"] != "Ready":
                        status = bound["status"]
                    client.call("Release", binding=1, revision=bound["revision"])
                counts[status] += 1
        print(len(items), "discoverable measurements", dict(counts))


if __name__ == "__main__":
    main()
