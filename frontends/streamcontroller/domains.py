"""The kinds of action this plugin offers, as data.

A domain is a row in a table: what the daemon calls it, what it is called on the
deck, which family it belongs to, and the gestures it understands. Nothing in
main.py or config.py names audio. A new family (system, lights, anything a
Provider grows) is new rows here, plus a card style in dial.py if it needs one.

An Op is one thing a physical gesture can do. Each becomes a StreamController
event assigner, so the host's own input editor is the only place a gesture is
mapped to a meaning. There is no second mapping UI inside the plugin.
"""
from dataclasses import dataclass
from src.backend.DeckManagement.InputIdentifier import Input


@dataclass(frozen=True)
class Op:
    id: str                 # saved by the host in the page: never rename one
    label: str
    action: str             # a card action id, or a local one (see LOCAL)
    direction: int = 0      # +1 / -1 for a delta action
    event: str = ""         # key into EVENTS; empty means "assign it yourself"


# Handled by the plugin, not offered to the daemon.
LOCAL = ("cycle", "reset-clip", "monitor", "bus-mode", "bus-level", "bus-mute")

EVENTS = {
    "key": lambda: Input.Key.Events.DOWN,
    "press": lambda: Input.Dial.Events.DOWN,
    "right": lambda: Input.Dial.Events.TURN_CW,
    "left": lambda: Input.Dial.Events.TURN_CCW,
    "touch": lambda: Input.Dial.Events.SHORT_TOUCH_PRESS,
    "hold": lambda: Input.Dial.Events.LONG_TOUCH_PRESS,
}

NEXT_TARGET = Op("next-target", "Next target", "cycle", 0, "touch")
RESET_CLIP = Op("reset-clip", "Reset clipping indicator", "reset-clip")

LEVEL = (
    Op("volume-up", "Volume up", "audio-set-level", 1, "right"),
    Op("volume-down", "Volume down", "audio-set-level", -1, "left"),
    Op("mute-dial", "Toggle mute (dial press)", "output-mute", 0, "press"),
    Op("mute-key", "Toggle mute (key)", "output-mute", 0, "key"),
    NEXT_TARGET,
    RESET_CLIP,
)

PLAYER = (
    Op("next-track", "Next track", "player-next", 1, "right"),
    Op("previous-track", "Previous track", "player-previous", -1, "left"),
    Op("play-pause-dial", "Play / pause (dial press)", "play-pause", 0, "press"),
    Op("play-pause-key", "Play / pause (key)", "play-pause", 0, "key"),
    NEXT_TARGET,
    Op("bus-mode", "Switch playback / volume", "bus-mode", 0, "hold"),
    Op("bus-up", "Shared bus volume up", "bus-level", 1),
    Op("bus-down", "Shared bus volume down", "bus-level", -1),
    Op("bus-mute", "Shared bus mute", "bus-mute"),
)

BALANCE = (
    Op("balance-right", "Balance right", "balance-adjust", 1, "right"),
    Op("balance-left", "Balance left", "balance-adjust", -1, "left"),
    Op("balance-centre-dial", "Centre (dial press)", "balance-center", 0, "press"),
    Op("balance-centre-key", "Centre (key)", "balance-center", 0, "key"),
    Op("balance-restore", "Restore saved position", "balance-restore"),
    NEXT_TARGET,
)


@dataclass(frozen=True)
class Domain:
    key: str                # the daemon's name for it; also the action id suffix
    label: str
    family: str
    ops: tuple
    meter: bool = False     # can show a live signal meter
    noun: str = "target"    # what one saved entry is called in the settings
    bar: str = "level"      # what its bar shows: "level", "position" or "progress"

    @property
    def title(self):
        return f"{self.family} · {self.label}"


DOMAINS = {d.key: d for d in (
    Domain("metrics", "Metric", "System",
           (NEXT_TARGET, Op("next-metric-key", "Next measurement", "cycle", 0, "key")), noun="measurement", bar="metric"),
    Domain("outputs", "Output", "Audio", LEVEL, meter=True, noun="output"),
    Domain("inputs", "Input", "Audio",
           LEVEL[:5] + (Op("monitor", "Toggle monitoring", "monitor", 0, "hold"),) + LEVEL[5:],
           meter=True, noun="input"),
    Domain("players", "Player", "Audio", PLAYER, noun="player", bar="progress"),
    Domain("last-player", "Last playing", "Audio", PLAYER, noun="player", bar="progress"),
    Domain("balance", "Balance", "Audio", BALANCE, noun="pair", bar="position"),
)}
