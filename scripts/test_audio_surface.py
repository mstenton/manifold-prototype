"""Private real socket, output and synthetic player. Never use a desktop daemon."""
import os
import struct
import tempfile
import runpy
import hashlib
import socket
import select
import subprocess
import sys
import json
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "frontends"))
from streamcontroller.client import Client, Refused
from streamcontroller.bridge import Bridge


def wait(predicate):
    deadline = time.monotonic() + 5
    while not predicate():
        if time.monotonic() >= deadline:
            raise AssertionError("condition still false")
        time.sleep(.025)


class SurfaceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        home = Path.home()
        if not str(home).startswith("/tmp/mf-audio-"):
            raise RuntimeError("Run inside scripts/audio-private")
        assert Path(os.environ["XDG_RUNTIME_DIR"]) == home / "run"
        assert os.environ["PULSE_SERVER"] == f"unix:{home}/run/pulse/native"
        cls.path = home / "run/manifold/daemon.sock"
        assert not cls.path.exists()
        config = home / "config/manifold"
        if Path(os.environ["XDG_CONFIG_HOME"]) != home / "config":
            raise RuntimeError("Private config required")
        config.mkdir(exist_ok=True)
        with (config / "config.toml").open("x") as fixture:
            fixture.write('[audio.balance]\nDesk=["output:manifold_fixture","output:mf_other"]\n')
            fixture.write('[audio.scenes.Meeting]\n"output:manifold_fixture" = {level=42}\n')
        cls.daemon = subprocess.Popen([ROOT / "target/debug/manifold-daemon"])
        wait(cls.path.exists)

    @classmethod
    def tearDownClass(cls):
        cls.daemon.terminate()
        cls.daemon.wait(5)

    def client(self):
        client = Client()
        self.addCleanup(client.close)
        return client

    @staticmethod
    def bind(client, domain, number=1):
        choices = client.call("Discover", domain=domain)["items"]
        assert len(choices) == 1, choices
        return client.call("Bind", binding=number, candidate=choices[0]["candidate"])

    def test_visible_meter(self):
        def taps():
            return sum(1 for obj in json.loads(subprocess.check_output(["pw-dump"]))
                       if obj.get("info", {}).get("props", {}).get("node.name","").startswith("manifold-meter-"))
        c = self.client()
        self.assertIn("meter", c.features)
        subprocess.run(["pw-cli","create-node","adapter",
                        "{ factory.name=support.null-audio-sink node.name=mf_mic media.class=Audio/Source/Virtual object.linger=true audio.position=[ FL FR ] }"],check=True)
        wait(lambda: c.call("Discover", domain="inputs")["items"])
        bound = self.bind(c, "inputs")
        args = dict(binding=1, revision=bound["revision"])
        with self.assertRaisesRegex(Refused, "Denied"):
            c.call("Watch", **args, fields=["meter"])
        c.call("Watch", **args, fields=["card"])
        time.sleep(.15)
        self.assertEqual(taps(), 0)
        result = c.call("Watch", **args, fields=["card","mic-meter"])
        self.assertIn("level",result)
        wait(lambda: taps()==1)
        start = time.monotonic()
        frames = 0
        while time.monotonic()-start < .5:
            if b"\n" not in c.buffer and not select.select([c.sock], [], [], .05)[0]:
                continue
            c.receive()
            if 1 in c.meters:
                revision, sample = c.meters.pop(1)
                self.assertEqual(revision, args["revision"])
                self.assertEqual(sample,[0,0,False])
                frames += 1
        self.assertTrue(1 <= frames <= 14, frames)
        c.call("Watch", **args, fields=[])
        wait(lambda: taps()==0)
        bridge = Bridge(lambda callback, *args: callback(*args))
        self.addCleanup(bridge.worker.join, 3)
        self.addCleanup(bridge.close)
        slot = bridge.show(bound["selector"], lambda *_: None, "inputs", "mic-meter")
        wait(lambda: slot.sample is not None)
        self.assertEqual(slot.sample, (0,0,False))
        bridge.hide(slot)
        wait(lambda: not slot.revision and taps()==0)
        for n in (2,3):
            bound = self.bind(c,"outputs",n)
            c.call("Watch", binding=n, revision=bound["revision"],fields=["meter"])
        wait(lambda: taps()==1)
        # A changing synthetic waveform defeats the relay's duplicate suppression.
        with tempfile.TemporaryFile(dir=Path.home()) as signal:
            for index in range(200):
                amplitude = (index % 99 + 1) / 100
                signal.write(struct.pack("<ffff", amplitude, amplitude, -amplitude, -amplitude) * 240)
            signal.seek(0)
            with subprocess.Popen(["pw-cat","-p","--raw","--target","manifold_fixture",
                                   "--format","f32","--rate","48000","--channels","2","-"],
                                  stdin=signal) as player:
                frames = []
                start = time.monotonic()
                while time.monotonic()-start < 1:
                    if b"\n" not in c.buffer and not select.select([c.sock], [], [], .04)[0]:
                        continue
                    c.receive()
                    if 3 in c.meters:
                        revision, sample = c.meters.pop(3)
                        self.assertEqual(revision, bound["revision"])
                        if sample and sample[1]:
                            self.assertTrue(0 <= sample[0] <= sample[1] <= 1000)
                            frames.append(tuple(sample))
                player.terminate()
                print("Active meter frames in one second",len(frames))
                self.assertTrue(2 <= len(set(frames)) <= len(frames) <= 27)
        c.call("Release",binding=3,revision=bound["revision"])
        self.assertEqual(taps(),1)
        c.close()
        wait(lambda: taps()==0)

    def test_y_explicit_virtual_bus(self):
        c = self.client()
        self.assertFalse(c.call("Discover",domain="buses")["items"])
        player = self.bind(c,"players")
        subprocess.run(["pw-cli","create-node","adapter",
                        "{ factory.name=support.null-audio-sink node.name=mf_bus node.virtual=true media.class=Audio/Sink object.linger=true audio.position=[ FL FR ] }"],check=True)
        bus_id = next(obj["id"] for obj in json.loads(subprocess.check_output(["pw-dump"]))
                      if obj.get("info", {}).get("props", {}).get("node.name") == "mf_bus")
        try:
            wait(lambda: c.call("Discover",domain="buses")["items"])
            bus = self.bind(c,"buses",2)
            args = dict(binding=2,revision=bus["revision"])
            self.assertNotIn("output-default", str(bus["actions"]))
            row = {"selection":{"identity":"fixture"},"volume_bus":{"version":2,
                   "properties":{"node.name":"mf_bus","media.class":"Audio/Sink"}}}
            source = json.dumps({"id":"org_monolith_Audio::media","settings":{
                "action_configuration":{"version":1,"media_bindings":[row]}}}).encode()
            target = {"selector":player["selector"]}
            review = {"sha256":hashlib.sha256(source).hexdigest(),"actions":[{
                "domain":"players","accepted":True,"settings":{"targets":[target],"left":"bus-level"}}]}
            migrate = runpy.run_path(str(ROOT/"scripts/audio-stage"))["migrate"]
            with self.assertRaisesRegex(ValueError,"explicit volume bus"):
                migrate(source,review)
            target["bus"] = bus["selector"]
            candidate = json.loads(migrate(source,review))
            self.assertEqual(candidate["settings"]["targets"][0]["bus"],bus["selector"])
            c.call("Invoke",**args,action="audio-set-level",argument=-2500)
            wait(lambda: "97.5%" in str(c.call("Read",**args)["card"]))
        finally:
            subprocess.run(["pw-cli","destroy",str(bus_id)],check=True)
        wait(lambda: c.call("Read",**args)["status"]=="Missing")
        with self.assertRaises(Refused):
            c.call("Invoke",**args,action="output-mute",argument=None)
        self.assertIn("play-pause",str(c.call("Read",binding=1,revision=player["revision"])))

    def test_z_balance_explicit_restore_after_restart(self):
        subprocess.run(["pw-cli","create-node","adapter",
                        "{ factory.name=support.null-audio-sink node.name=mf_other media.class=Audio/Sink object.linger=true audio.position=[ FL FR ] }"],check=True)
        a = self.client()
        b = self.client()
        wait(lambda: len(a.call("Discover", domain="outputs")["items"]) == 2)
        initial = self.bind(a,"balance")
        self.assertIn("Capture", str(initial))
        args = dict(binding=1, revision=initial["revision"])
        def invoke(client, opts, name, arg=None):
            return client.call("Invoke", **opts, action="balance-" + name, argument=arg)
        token = invoke(a,args,"capture")["challenge"]
        a.call("Confirm",**args,challenge=token,accept=True)
        second = b.call("Bind",binding=1,selector=initial["selector"])
        copy = dict(binding=1,revision=second["revision"])
        b.call("Watch",**copy,fields=["card"])
        invoke(a,args,"left",50000)
        invoke(a,args,"adjust",100000)
        wait(lambda: "Position 100%" in str(b.call("Read",**copy)))
        details = b.call("Read", **copy)["card"]["details"]
        self.assertTrue(any(line.startswith("Left ") and " · Right " in line for line in details))
        self.assertIn("Desired 0.00% / 100.00%", details[-1])
        self.assertIn("Observed 0.00% / 100.00%", details[-1])
        invoke(b,copy,"center")
        self.assertIn("Observed 50.00% / 100.00%", str(a.call("Read",**args)))
        subprocess.run(["wpctl","set-volume","@DEFAULT_AUDIO_SINK@","0.25"],check=True)
        wait(lambda: "Observed levels differ" in str(a.call("Read",**args)))
        a.close()
        b.close()
        type(self).daemon.terminate()
        type(self).daemon.wait(5)
        type(self).daemon = subprocess.Popen([ROOT / "target/debug/manifold-daemon"])
        time.sleep(.15)
        c = self.client()
        restored = c.call("Bind",binding=1,selector=initial["selector"])
        comparison = restored["card"]["details"][-1]
        self.assertIn("Desired 50.00% / 100.00%", comparison)
        self.assertIn("Observed 25.00% / 100.00%", comparison)
        args["revision"]=restored["revision"]
        invoke(c,args,"restore")
        self.assertIn("Observed 50.00% / 100.00%",str(c.call("Read",**args)))

    def test_independent_bindings_and_fresh_arguments(self):
        a, b = self.client(), self.client()
        self.assertNotEqual(a.epoch, b.epoch)
        first = self.bind(a, "outputs")
        saved = first["selector"]
        self.assertNotIn("manifold_fixture", str(saved))
        second = b.call("Bind", binding=1, selector=saved)
        left = dict(binding=1, revision=first["revision"])
        right = dict(binding=1, revision=second["revision"])
        b.call("Watch", fields=["card"], **right)
        for bad in [True, 0, "-2.500", 100001, -100001, 1.5]:
            with self.assertRaisesRegex(Refused, "InvalidArgument"):
                a.call("Invoke", **left, action="audio-set-level", argument=bad)
        a.call("Invoke", **left, action="audio-set-level", argument=-2500)
        wait(lambda: "97.5%" in str(b.call("Read", **right)["card"]))
        self.assertIn((1, second["revision"]), b.changed)
        with socket.socket(socket.AF_UNIX) as launcher:
            launcher.connect(str(self.path))
            launcher.sendall(json.dumps({"Hello": {"version":1,"role":"Launcher","attach":False,"providers":"counter"}}).encode()+b"\n")
            self.assertIn(b"Welcome", launcher.recv(4096))
        self.assertEqual(b.call("Read", **right)["status"], "Ready")
        self.bind(a, "players")
        with self.assertRaisesRegex(Refused, "Stale"):
            a.call("Invoke", **left, action="output-mute", argument=None)
        b.call("Invoke", **right, action="audio-set-level", argument=2500)
        b.call("Release", **right)
        b.call("Release", **right)
        with self.assertRaisesRegex(Refused, "Stale"):
            b.call("Read", **right)
        a.close()
        c = self.client()
        self.assertEqual(c.call("Bind", binding=4, selector=saved)["status"], "Ready")

    def test_last_playing_is_scoped_to_visible_history(self):
        c = self.client()
        self.assertFalse(c.call("Discover",domain="last-player")["items"])
        player = self.bind(c,"players")
        c.call("Invoke",binding=1,revision=player["revision"],action="play-pause",argument=None)
        wait(lambda: c.call("Discover",domain="last-player")["items"])
        last = self.bind(c,"last-player",2)
        ref = dict(binding=2,revision=last["revision"])
        c.call("Watch",**ref,fields=["card","progress"])
        c.call("Invoke",**ref,action="play-pause",argument=None)
        wait(lambda: any(a["label"]=="Play" for a in c.call("Read",**ref).get("actions",[])))
        c.call("Release",**ref)
        self.assertEqual(c.call("Bind",binding=2,selector=last["selector"])["status"], "Missing")

    def test_migrate_and_roll_back_a_private_page_copy(self):
        c = self.client()
        selector = self.bind(c, "outputs")["selector"]
        root = Path.home()
        pages = root / "synthetic-pages"
        pages.mkdir()
        source = pages / "demo.json"
        legacy = {"id":"org_monolith_Audio::endpoint","settings":{
            "active_output_target":"active","output_targets":[{"key":"active","custom_name":"Speaker",
            "configuration":{"version":1,"bindings":[{"selection":{"version":2,"properties":
            {"media.class":"Audio/Sink","node.name":"manifold_fixture"}}}]}}]}}
        original = json.dumps({"actions":[legacy,legacy],"unrelated":["untouched"]}).encode()
        source.write_bytes(original)
        accepted = {"accepted":True,"domain":"outputs","order":["active"],
                    "settings":{"targets":[{"selector":selector}]}}
        review = root / "review.json"
        review.write_text(json.dumps({"sha256":hashlib.sha256(original).hexdigest(),
                                      "actions":[accepted, accepted]}))
        stage = runpy.run_path(str(ROOT/"scripts/audio-stage"))["stage"]
        migrate = runpy.run_path(str(ROOT/"scripts/audio-stage"))["migrate"]
        for kind, domain in [("balance", "balance"), ("audio-input", "inputs")]:
            broken = json.dumps({"id": "org_monolith_Audio::" + kind, "settings": {}}).encode()
            target = {"selector": dict(selector, domain=domain)}
            if domain == "inputs":
                target["monitor"] = dict(selector, domain="playback")
            with self.assertRaisesRegex(ValueError, "legacy relationship"):
                migrate(broken, {"sha256": hashlib.sha256(broken).hexdigest(),
                                 "actions": [{"accepted": True, "domain": domain,
                                              "settings": {"targets": [target]}}]})
        staged = stage(source, review, root)
        self.assertEqual(source.read_bytes(), original)
        self.assertEqual((staged/"original.page").read_bytes(),original)
        candidate = json.loads((staged/"candidate.page").read_bytes())
        self.assertEqual(candidate["unrelated"],["untouched"])
        for index,action in enumerate(candidate["actions"],2):
            self.assertEqual(action["id"],"org_manifold_Surface::outputs")
            selected = action["settings"]["targets"][action["settings"]["index"]]
            self.assertEqual(selected["name"],"Speaker")
            self.assertEqual(c.call("Bind",binding=index,selector=selected["selector"])["status"],"Ready")
        source.write_bytes(original+b" ")
        with self.assertRaisesRegex(ValueError,"changed after review"):
            stage(source, review, root)
        source.write_bytes((staged/"original.page").read_bytes())
        self.assertEqual(source.read_bytes(),original)

    def test_monitor_stays_on_one_explicit_stream(self):
        c = self.client()
        def playback():
            proc = subprocess.Popen(["pw-cat", "-p", "--raw", "--properties",
                                     "{ application.id=org.manifold.monitor node.name=mf_monitor }", "-"],
                                    stdin=open_zero)
            self.addCleanup(proc.wait, 3)
            self.addCleanup(proc.terminate)
            return proc
        def discover():
            return c.call("Discover", domain="playback")["items"]
        self.assertFalse(discover())
        with open("/dev/zero", "rb") as open_zero:
            first = playback()
            wait(lambda: len(discover()) == 1)
            target = self.bind(c, "playback")
            current = dict(binding=1, revision=target["revision"])
            c.call("Watch", fields=["card"], **current)
            c.call("Invoke", action="output-mute", argument=None, **current)
            wait(lambda: "Muted" in str(c.call("Read", **current)["card"]))
            self.assertNotIn("Muted", str(self.bind(c, "outputs", 2)["card"]))
            other = playback()
            wait(lambda: len(discover()) == 2)
            self.assertEqual(c.call("Read", **current)["status"], "Ambiguous")
            first.terminate()
            first.wait(3)
            wait(lambda: len(discover()) == 1)
            with self.assertRaisesRegex(Refused, "Stale"):
                c.call("Invoke", action="output-mute", argument=None, **current)
            self.assertEqual(c.call("Read", **current)["status"], "Ready")
            other.terminate()
            other.wait(3)
            wait(lambda: not discover())
            self.assertEqual(c.call("Read", **current)["status"], "Missing")
            self.assertNotIn("Muted", str(self.bind(c, "outputs", 2)["card"]))

    def test_scene_preview_rejects_stale_confirmation(self):
        c = self.client()
        scene = self.bind(c, "scenes")
        self.assertIn("100% → 42%", str(scene["card"]))
        args = dict(binding=1, revision=scene["revision"])
        def challenge():
            return c.call("Invoke", **args, action="scene-apply", argument=None)["challenge"]
        token = challenge()
        output = self.bind(c, "outputs", 2)
        def adjust(delta):
            c.call("Invoke", binding=2, revision=output["revision"],
                   action="audio-set-level", argument=delta)
        adjust(-1000)
        with self.assertRaisesRegex(Refused, "Stale"):
            c.call("Confirm", **args, challenge=token, accept=True)
        current = c.call("Read", **args)
        self.assertIn("99% → 42%", str(current["card"]))
        token = challenge()
        self.assertEqual(c.call("Confirm", **args, challenge=token, accept=True)["status"],
                         "Succeeded")
        with self.assertRaisesRegex(Refused, "Stale"):
            c.call("Confirm", **args, challenge=token, accept=True)
        self.assertIn("Applied", str(c.call("Read", **args)["card"]))
        adjust(58000)

    def test_non_audio_and_denials(self):
        c = self.client()
        counter = self.bind(c, "counter")
        self.assertIn("Counter", counter["card"]["title"])
        with self.assertRaisesRegex(Refused, "Denied"):
            c.call("Discover", domain="@system #audio")
        with self.assertRaisesRegex(Refused, "Denied"):
            c.call("Discover", domain="files")
        with self.assertRaisesRegex(Refused, "Unsupported"):
            c.call("Invoke", binding=1, revision=counter["revision"],
                   action="output-mute", argument=None)
        missing = dict(counter["selector"], key="0"*40)
        self.assertEqual(c.call("Bind", binding=1, selector=missing)["status"], "Missing")
        original = c.epoch
        c.epoch += 1
        with self.assertRaisesRegex(Refused, "Stale"):
            c.call("Discover", domain="outputs")
        c.epoch = original
        c.sequence -= 1
        with self.assertRaisesRegex(Refused, "InvalidRequest"):
            c.call("Discover", domain="outputs")
        self.assertEqual(c.sock.recv(1), b"")

    def test_page_copy_and_reconnect(self):
        c = self.client()
        selector = self.bind(c, "outputs")["selector"]
        bridge = Bridge(lambda callback, *args: callback(*args))
        self.addCleanup(bridge.worker.join, 3)
        self.addCleanup(bridge.close)
        snapshots = []
        def notify(slot, result, pixels):
            snapshots.append((id(slot), result["status"]))
        one, two = (bridge.show(selector, notify) for _ in range(2))
        wait(lambda: all((id(s), "Ready") in snapshots for s in (one, two)))
        bridge.hide(one)
        wait(lambda: not one.revision)
        self.assertTrue(two.revision)
        with self.assertRaises(Refused):
            bridge.invoke(one, "output-mute")
        snapshots.clear()
        type(self).daemon.terminate()
        type(self).daemon.wait(5)
        wait(lambda: (id(two), "Offline") in snapshots)
        with self.assertRaises(Refused):
            bridge.invoke(two, "output-mute")
        type(self).daemon = subprocess.Popen([ROOT / "target/debug/manifold-daemon"])
        wait(lambda: (id(two), "Ready") in snapshots)
        self.assertNotIn((id(one), "Ready"), snapshots)
        self.assertNotIn("Muted", str(self.bind(self.client(), "outputs")["card"]))
        bridge.hide(two)
        wait(lambda: not two.revision)

    def test_limits_and_recovery(self):
        clients = [self.client() for _ in range(8)]
        with self.assertRaisesRegex(Refused, "Busy"):
            self.client()
        slow = clients[0]
        slow.sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1024)
        # Fire more than the credit window without reading replies.
        burst = b"".join(json.dumps({"Surface":{"id":i,"epoch":slow.epoch,
                          "op":{"Discover":{"domain":"counter"}}}}).encode() + b"\n" for i in range(2, 120))
        slow.sock.sendall(burst)
        self.assertEqual(self.bind(clients[1], "counter")["status"], "Ready")
        for client in clients:
            client.close()

    def test_oversize_and_unsupported_handshake(self):
        for data in [b'{"Surface":' + b' ' * 65536,
                     b'{"Surface":{"id":1,"op":{"SurfaceHello":{"versions":[9],"features":[]}}}}\n']:
            with socket.socket(socket.AF_UNIX) as sock:
                sock.settimeout(2)
                sock.connect(str(self.path))
                sock.sendall(data)
                if data.endswith(b"\n"):
                    self.assertIn(b"UnsupportedVersion", sock.recv(4096))
                try:
                    self.assertEqual(sock.recv(1), b"")
                except ConnectionResetError:
                    pass
if __name__ == "__main__": unittest.main()
