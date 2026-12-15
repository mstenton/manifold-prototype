"""One-time move from gestures (key, press, left, right, touch) to operations.

Before, every action registered five host event assigners named after the
physical gesture, and the plugin's own settings said what each did. Now each
operation is its own assigner (domains.py) and the host's input editor is the
only mapping. A page saved the old way names assigners that no longer exist,
which would leave those events unassigned. `plan` works out, from the old
assigner ids in the page and the old gesture settings in the action, which
operation each event should now run. It is pure data, so it is tested without
the host; main.py applies the result and records that it has done so.
"""

VERSION = 2

# Where each old assigner sat until a person moved it in the host's editor.
LEGACY = {"key": "Key Down", "press": "Dial Down", "right": "Dial Turn CW",
          "left": "Dial Turn CCW", "touch": "Dial Touchscreen Short Press"}

# What each old gesture did until the action's own settings said otherwise.
DEFAULT_ACTION = {
    "level": {"key": "output-mute", "press": "output-mute", "left": "audio-set-level",
              "right": "audio-set-level", "touch": "cycle"},
    "player": {"key": "play-pause", "press": "play-pause", "left": "player-previous",
               "right": "player-next", "touch": "cycle"},
    "balance": {"key": "balance-center", "press": "balance-center", "left": "balance-adjust",
                "right": "balance-adjust", "touch": "cycle"},
}
KIND = {"outputs": "level", "inputs": "level", "players": "player",
        "last-player": "player", "balance": "balance"}


def operation(domain, gesture, action):
    """The operation of this domain that an old gesture's action became."""
    direction = {"left": -1, "right": 1}.get(gesture, 0)
    found = [op for op in domain.ops if op.action == action]
    if len(found) > 1:
        found = [op for op in found if op.direction == direction] or found
    if len(found) > 1:
        found = [op for op in found if op.id.endswith("-key") == (gesture == "key")] or found
    return found[0] if found else None


def plan(domain, settings, assignments, dial):
    """(events to assign, settings with the old keys removed).

    Each event to assign is (event string name, operation id or None). Events
    that already name an operation, or that were left unassigned on purpose,
    are not touched.
    """
    events = {name: gesture for gesture, name in LEGACY.items()
              if (name == "Key Down") != dial}
    for name, assigned in assignments.items():
        if assigned in LEGACY:
            events[name] = assigned
        elif name in events:
            del events[name]            # already an operation, or unassigned
    kind = DEFAULT_ACTION[KIND[domain.key]]
    changes = []
    for name, gesture in events.items():
        action = settings.get(gesture) or kind[gesture]
        op = operation(domain, gesture, action)
        # An operation on its own default event needs no override.
        wanted = op.id if op else None
        if op and name not in assignments and op.event and _event(op.event) == name:
            continue
        changes.append((name, wanted))
    cleaned = {k: v for k, v in settings.items() if k not in LEGACY}
    cleaned["gestures"] = VERSION
    return changes, cleaned


def _event(key):
    return {**LEGACY, "hold": "Dial Touchscreen Long Press"}[key]


def needed(settings):
    return settings.get("gestures") != VERSION
