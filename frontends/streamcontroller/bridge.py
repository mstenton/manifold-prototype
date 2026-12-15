"""One bounded I/O worker shared by every visible action in a plugin."""
from dataclasses import dataclass
from queue import Queue, Full, Empty
import select
import threading
import time
from .client import Client, Refused


@dataclass
class Slot:
    selector: dict
    notify: object
    revision: int = 0
    epoch: int = 0
    image: int = 0
    pixels: bytes = None
    meter: str = ""
    sample: tuple = None


class Bridge:
    def __init__(self, dispatch):
        self.dispatch = dispatch
        self.lock = threading.Lock()
        self.visible = {}
        self.commands = Queue(64)
        self.connected = False
        self.protocol = None
        self.features = ()
        self.found = {}
        self.stop = threading.Event()
        self.worker = threading.Thread(target=self._run, daemon=True)
        self.worker.start()

    def show(self, selector, notify, domain=None, meter=""):
        # Validate the protocol envelope only. The key belongs to Core.
        if domain is not None and (not isinstance(selector, dict) or selector.get("domain") != domain):
            raise Refused("Invalid selection")
        slot = Slot(selector, notify, meter=meter)
        with self.lock:
            for number in range(64):
                if number not in self.visible:
                    self.visible[number] = slot
                    return slot
        raise Refused("Busy")

    def hide(self, slot):
        with self.lock:
            self.visible = {n: s for n, s in self.visible.items() if s is not slot}

    def _submit(self, command):
        try:
            self.commands.put_nowait(command)
        except Full:
            raise Refused("Busy") from None

    def invoke(self, slot, action, argument=None):
        with self.lock:
            if not slot or not slot.revision or not slot.epoch:
                raise Refused("Offline")
            self._submit(("invoke", slot, slot.epoch, slot.revision, action, argument))

    def discover(self, domain, callback, fresh=False):
        """Candidates for a domain. Answers from a ten second cache unless asked
        for fresh ones: each candidate costs a bind and release round trip."""
        cached = self.found.get(domain)
        if cached and not fresh and time.monotonic() - cached[0] < 10:
            self.dispatch(callback, list(cached[1]))
            return

        def remember(choices):
            if choices:     # a failed or empty search is never served from the cache
                self.found[domain] = (time.monotonic(), list(choices))
            callback(choices)
        self._submit(("discover", domain, remember))

    def summary(self):
        """What the settings page shows. Read without the I/O thread's help."""
        with self.lock:
            slots = list(self.visible.values())
        return {"connected": self.connected, "protocol": self.protocol,
                "features": tuple(self.features), "bindings": len(slots),
                "meters": sum(1 for s in slots if s.meter)}

    def close(self):
        self.stop.set()

    def _snapshot(self, client, number, slot, result):
        if result.get("status") != "Ready":
            slot.sample = None
        if result.get("image") != slot.image:
            slot.image = result.get("image")
            slot.pixels = None
            if slot.image:
                try:
                    image = client.call("Image", binding=number, revision=slot.revision,
                                        handle=slot.image)
                    slot.pixels = bytes.fromhex(image["rgba"])
                except Refused:
                    pass
        self.dispatch(slot.notify, slot, result, slot.pixels)

    def _discover(self, client, domain, callback):
        # A reserved temporary ID never displaces a page binding.
        choices = []
        token = None
        while len(choices) < 128:
            page = client.call("Discover", domain=domain, continuation=token)
            for candidate in page["items"]:
                if not candidate["persistent"]:
                    continue
                try:
                    found = client.call("Bind", binding=65535, candidate=candidate["candidate"])
                except Refused as error:
                    if str(error) in ("Stale", "Missing", "Ambiguous"):
                        continue
                    raise
                choices.append((found["card"]["title"], found["selector"]))
                client.call("Release", binding=65535, revision=found["revision"])
            token = page.get("continuation")
            if not token:
                break
        self.dispatch(callback, choices)

    def _session(self, client):
        active = {}
        while not self.stop.is_set():
            with self.lock:
                desired = self.visible.copy()
            for n, slot in list(active.items()):
                if desired.get(n) is not slot:
                    client.call("Release", binding=n, revision=slot.revision)
                    slot.revision = 0
                    del active[n]
            for n, slot in desired.items():
                if n not in active:
                    try:
                        bound = client.call("Bind", binding=n, selector=slot.selector)
                        slot.epoch = client.epoch
                        slot.revision = bound["revision"]
                        active[n] = slot
                        result = client.call("Watch", binding=n, revision=slot.revision,
                                             fields=["card"] + ([slot.meter] if slot.meter and "meter" in client.features else []))
                        self._snapshot(client, n, slot, result)
                    except Refused as error:
                        self.dispatch(slot.notify, slot, {"status": str(error)}, None)
                        self.hide(slot)
            try:
                task = self.commands.get(timeout=0.04)
            except Empty:
                task = None
            if task and task[0] == "discover":
                try:
                    self._discover(client, *task[1:])
                except Refused:
                    self.dispatch(task[2], [])
            elif task:
                _, slot, epoch, revision, action, argument = task
                with self.lock:
                    number = next((n for n, s in self.visible.items() if s is slot), None)
                if active.get(number) is slot and epoch == client.epoch and revision == slot.revision:
                    try:
                        client.call("Invoke", binding=number, revision=revision,
                                    action=action, argument=argument)
                    except Refused as error:
                        self.dispatch(slot.notify, slot, {"status": str(error)}, None)
                    except (OSError, ValueError, KeyError):
                        self.dispatch(slot.notify, slot, {"status": "UnknownOutcome"}, None)
                        raise
                    client.changed.add((number, revision))
            if not active and self.commands.empty():
                return
            for _ in range(32):
                if b"\n" not in client.buffer and not select.select([client.sock], [], [], 0)[0]:
                    break
                client.receive()
            for number, (revision, sample) in client.meters.items():
                slot = active.get(number)
                if slot and slot.meter and revision == slot.revision:
                    slot.sample = tuple(sample) if sample else None
            client.meters.clear()
            updates, client.changed = client.changed, set()
            for number, revision in updates:
                slot = active.get(number)
                if slot and slot.revision == revision:
                    result = client.call("Read", binding=number, revision=revision)
                    self._snapshot(client, number, slot, result)

    def _run(self):
        while not self.stop.is_set():
            with self.lock:
                idle = not self.visible
            if idle and self.commands.empty():
                self.stop.wait(0.1)
                continue
            client = None
            try:
                client = Client()
                self.connected, self.protocol, self.features = True, 1, client.features
                self._session(client)
            except (OSError, ValueError, KeyError, Refused):
                self.connected = False
                with self.lock:
                    slots = list(self.visible.values())
                for slot in slots:
                    slot.epoch = slot.revision = slot.image = 0
                    slot.pixels = slot.sample = None
                    self.dispatch(slot.notify, slot, {"status": "Offline"}, None)
                # An interrupted action may already have run. Nothing queued
                # before the disconnect can be sent to the next epoch.
                while True:
                    try:
                        task = self.commands.get_nowait()
                        if task[0] == "discover":
                            self.dispatch(task[2], [])
                    except Empty:
                        break
                self.stop.wait(1)
            finally:
                self.connected = False
                if client:
                    client.close()
