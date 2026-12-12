pragma Singleton
import QtQuick

// What a key means after the Super tap, while the shell is a bar and waiting:
// one key chooses a mode, the way a chord does (Super, then P). Space is the
// standard prompt. These are the modes the Hyprland bindings had (SUPER + key),
// so both ways in keep working. A key that is not here is typed into the
// standard prompt, so the bar never swallows a letter.
//
// `providers` are what the mode searches (the daemon names them), `start` what
// it begins with already committed.
QtObject {
    readonly property var modes: ({
        " ": { label: "search", providers: "", start: "" },
        "/": { label: "clipboard", providers: "clipboard", start: "" },
        ".": { label: "emoji", providers: "emoji", start: "" },
        "p": { label: "pass", providers: "pass", start: "" },
        "b": { label: "browser", providers: "browser", start: "" },
        "m": { label: "music", providers: "music", start: "" },
        "g": { label: "games", providers: "games", start: "" },
        "w": { label: "windows", providers: "apps", start: "#running" }
    })
    // In the order the bar shows them.
    readonly property var order: [" ", "/", ".", "p", "b", "m", "g", "w"]
    function hint(key) { return key === " " ? "␣" : key; }
}
