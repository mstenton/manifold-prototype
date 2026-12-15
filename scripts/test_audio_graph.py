"""Verify the isolated graph example independently with pw-dump."""
from pathlib import Path
import json
import os
import subprocess
import time

root = Path(__file__).resolve().parents[1]
home = Path.home()
if (home.parent != Path("/tmp") or not home.name.startswith("mf-audio-")
        or any(Path(os.environ[k]).resolve() != home / "run"
               for k in ("XDG_RUNTIME_DIR", "PIPEWIRE_RUNTIME_DIR"))
        or os.environ["PIPEWIRE_REMOTE"] != "pipewire-0"):
    raise RuntimeError("Run with scripts/audio-private")
program = [root / "target/debug/examples/private_graph",
           root / "scripts/audio-graph-fixture.json"]


def snapshot():
    nodes = {}
    for row in json.loads(subprocess.check_output(["pw-dump"], timeout=3)):
        if row["type"].endswith(":Node"):
            props = row["info"]["props"]
            name = props.get("node.name", "")
            if name.startswith("mf-private-") or name == "manifold_fixture":
                nodes[name] = props["object.serial"]
    return nodes


def until(check):
    deadline = time.monotonic() + 4
    while not check(snapshot()):
        if time.monotonic() > deadline:
            raise AssertionError(snapshot())
        time.sleep(.01)


initial = snapshot()
assert set(initial) == {"manifold_fixture"}
subprocess.run(program, check=True, timeout=5)
assert initial == snapshot()
for interrupt in (False, True, False):
    with subprocess.Popen(program + ["--apply"]) as owner:
        try:
            until(lambda nodes: len(nodes) == 6)
            if interrupt:
                owner.kill()
            code = owner.wait(5)
            assert code == (-9 if interrupt else 0), code
        finally:
            if owner.poll() is None:
                owner.kill()
    until(lambda nodes: nodes == initial)
print("Preview, normal removal, owner loss and recreation passed")
