"""Same-user, bounded, synchronous transport. Run on the plugin I/O thread."""
import json
import os
import socket
import struct
from pathlib import Path

LIMIT = 65536


class Refused(Exception):
    pass


class Client:
    def __init__(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(2)
        self.sequence = 0
        self.epoch = None
        self.changed = set()
        self.meters = {}
        self.buffer = bytearray()
        try:
            path = Path(os.environ["XDG_RUNTIME_DIR"]) / "manifold" / "daemon.sock"
            self.sock.connect(str(path))
            _, uid, _ = struct.unpack("3i", self.sock.getsockopt(
                socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
            if uid != os.getuid():
                raise PermissionError("Wrong daemon owner")
            hello = self.call("SurfaceHello", versions=[1], features=["progress","rgba64","meter","measure"])
            if hello["version"] != 1:
                raise ValueError("Unsupported version")
            self.features = hello["features"]
            self.epoch = hello["epoch"]
        except Exception:
            self.close()
            raise

    def close(self):
        self.sock.close()

    def receive(self):
        while b"\n" not in self.buffer:
            if len(self.buffer) >= LIMIT:
                raise ValueError("Message too large")
            block = self.sock.recv(min(8192, LIMIT - len(self.buffer)))
            if not block:
                raise ConnectionError("Disconnected")
            self.buffer.extend(block)
        line, _, self.buffer = self.buffer.partition(b"\n")
        response = json.loads(line)["Surface"]
        if "meters" in response:
            for number, revision, sample in response["meters"]:
                self.meters[number] = (revision, sample)
            return None
        if "changed" in response:
            self.changed.update(map(tuple, response["changed"]))
            return None
        return response

    def call(self, operation, **args):
        self.sequence += 1
        op = {operation: args} if args else operation
        data = json.dumps({"Surface": {"id": self.sequence, "epoch": self.epoch,
                                        "op": op}}).encode() + b"\n"
        if len(data) > LIMIT:
            raise ValueError("Message too large")
        self.sock.sendall(data)
        while True:
            answer = self.receive()
            if answer is None:
                continue
            if answer["id"] != self.sequence:
                raise ValueError("Unexpected reply")
            if "error" in answer:
                raise Refused(answer["error"])
            return answer["result"]
