import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

// The one surface. It is not a toast corner and a bar and a launcher: it is a
// single control surface reflecting Manifold, and it changes shape as what
// Manifold has to show changes. It has three states, and which one it is in is
// only about who has the keyboard:
//
//   ambient: what Core says is current (the notifications still showing). No
//            keyboard; clicks outside the pill belong to whatever is beneath.
//   bar:     after a tap of Super. The pill has the keyboard and waits for a
//            chord (Chords.qml): one key chooses a mode, space is the standard
//            prompt, the arrows move through what is current.
//   prompt:  the pill is the typed prompt of a session (the default one, or a
//            mode's), drawn from the same frames the Rust launcher drew.
//
// Both sessions are the daemon's. This draws their frames and decides nothing
// about what a card is (§10).
PanelWindow {
    id: window

    property string mode: "ambient"
    readonly property bool prompting: mode === "prompt"
    readonly property bool barring: mode === "bar"
    readonly property bool typing: mode !== "ambient"

    readonly property var ambientCards: cardsOf(ambient.frame)
    readonly property var promptCards: cardsOf(prompt.frame)
    readonly property var shown: (prompting ? promptCards : ambientCards).slice(0, Theme.mostCards)
    readonly property bool open: typing || ambientCards.length > 0

    visible: open || pill.height > 1
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    anchors.top: true
    margins.top: 14
    implicitWidth: Theme.width + 24
    implicitHeight: 760
    // Clicks outside the pill belong to whatever is beneath.
    mask: Region { item: pill }

    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "manifold-shell"
    WlrLayershell.keyboardFocus: typing ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    // Sections flattened the way the Rust Frontend did it: a section's cards in
    // order, and its heading before the first.
    function cardsOf(frame) {
        if (!frame) return [];
        if (!frame.sections || frame.sections.length === 0) return frame.cards.map(c => ({ card: c, heading: "" }));
        const out = [];
        for (const section of frame.sections)
            section.cards.forEach((c, i) => out.push({ card: c, heading: i === 0 && section.heading ? section.heading : "" }));
        return out;
    }

    // A prompt on these Providers, committing `start` first. Empty is the
    // default session.
    function openPrompt(providers, start) {
        prompt.wanted = false;
        prompt.providers = providers === "" ? null : providers;
        prompt.start = start === "" ? null : start;
        prompt.environment = session.environmentOf();
        prompt.wanted = true;
        window.mode = "prompt";
    }

    function openBar() {
        prompt.wanted = false;
        window.mode = "bar";
    }

    function close() {
        window.mode = "ambient";
        prompt.wanted = false;
    }

    // What leases are held is what is on screen, so a card that is not shown is
    // not being kept live (§6.2).
    function reportVisible(sess, list) {
        sess.report(list.map(entry => entry.card.key));
    }

    QtObject {
        id: session
        // The environment programs started for the prompt run in is this
        // process's: the compositor's, as it was when the shell began (§15).
        function environmentOf() {
            const text = environ.text();
            const out = [];
            for (const pair of text.split("\0")) {
                const at = pair.indexOf("=");
                if (at > 0) out.push([bytes(pair.slice(0, at)), bytes(pair.slice(at + 1))]);
            }
            return out;
        }
        function bytes(text) {
            // JSON for a Rust Vec<u8>: UTF-8 as numbers. QML's JavaScript has
            // no TextEncoder, so the encoding is done by hand.
            const out = [];
            for (const ch of text) {
                const c = ch.codePointAt(0);
                if (c < 0x80) out.push(c);
                else if (c < 0x800) out.push(0xc0 | c >> 6, 0x80 | c & 0x3f);
                else if (c < 0x10000) out.push(0xe0 | c >> 12, 0x80 | c >> 6 & 0x3f, 0x80 | c & 0x3f);
                else out.push(0xf0 | c >> 18, 0x80 | c >> 12 & 0x3f, 0x80 | c >> 6 & 0x3f, 0x80 | c & 0x3f);
            }
            return out;
        }
    }

    FileView {
        id: environ
        path: "/proc/self/environ"
        blockLoading: true
    }

    Session {
        id: ambient
        role: "Toasts"
        providers: "notifications"
        start: "#toast"
        wanted: true
        onFramed: window.reportVisible(ambient, window.ambientCards.slice(0, Theme.mostCards))
        onGone: reconnect.restart()
    }

    Timer {
        id: reconnect
        interval: 3000
        onTriggered: { ambient.wanted = false; ambient.wanted = true; }
    }

    Session {
        id: prompt
        role: "Launcher"
        onFramed: window.reportVisible(prompt, window.promptCards.slice(0, Theme.mostCards))
        onGone: window.close()
    }

    // How the compositor reaches the shell. `bar` is the Super tap: it opens the
    // bar, and a second tap closes it. The others are the old bindings.
    IpcHandler {
        target: "manifold"
        function bar(): void { window.typing ? window.close() : window.openBar(); }
        function open(providers: string, start: string): void { window.openPrompt(providers, start); }
        function close(): void { window.close(); }
        function toggle(): void { window.prompting ? window.close() : window.openPrompt("", ""); }
    }

    // The pill. One rectangle that is whatever size its content needs.
    Rectangle {
        id: pill
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        width: window.open ? Theme.width : 0
        height: window.open ? column.implicitHeight + 2 * Theme.padding : 0
        radius: window.typing || window.shown.length > 1 ? Theme.radius + 4 : Theme.pillRadius
        color: Theme.background
        border.width: 1
        border.color: Theme.raised
        clip: true
        opacity: window.open ? 1 : 0

        Behavior on width { NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
        Behavior on height { NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
        Behavior on opacity { NumberAnimation { duration: Theme.animate } }
        Behavior on radius { NumberAnimation { duration: Theme.animate } }

        Column {
            id: column
            x: Theme.padding
            y: Theme.padding
            width: pill.width - 2 * Theme.padding
            spacing: 8

            Entry {
                visible: window.prompting
                width: parent.width
                frame: prompt.frame
            }

            Hints {
                visible: window.barring
                width: parent.width
            }

            Repeater {
                model: window.shown
                delegate: CardRow {
                    required property var modelData
                    width: column.width
                    card: modelData.card
                    heading: modelData.heading
                    highlighted: window.typing
                    onPicked: {
                        const sess = window.prompting ? prompt : ambient;
                        sess.intent({ PointAt: modelData.card.key });
                        sess.intent("Activate");
                    }
                }
            }
        }

        // The keyboard, whenever the shell has it.
        FocusScope {
            anchors.fill: parent
            focus: window.typing
            Keys.onPressed: event => {
                const key = keyOf(event);
                if (!key) return;
                event.accepted = true;
                if (window.prompting) prompt.press(key);
                else chord(key);
            }

            // In the bar a key is a chord, an arrow in what is current, or the
            // start of typing.
            function chord(key) {
                const code = key.code;
                if (code.Named === "Escape") { window.close(); return; }
                if (code.Named !== undefined) {
                    ambient.press(key);
                    return;
                }
                const mode = Chords.modes[code.Char];
                if (mode && !key.modifiers.control) {
                    window.openPrompt(mode.providers, mode.start);
                } else {
                    // Not a chord: it is the first letter of what is being typed.
                    window.openPrompt("", "");
                    prompt.press(key);
                }
            }

            function keyOf(event) {
                const named = {};
                named[Qt.Key_Up] = "Up";
                named[Qt.Key_Down] = "Down";
                named[Qt.Key_Left] = "Left";
                named[Qt.Key_Right] = "Right";
                named[Qt.Key_Return] = "Enter";
                named[Qt.Key_Enter] = "Enter";
                named[Qt.Key_Escape] = "Escape";
                named[Qt.Key_Tab] = "Tab";
                named[Qt.Key_Backspace] = "Backspace";
                const control = (event.modifiers & Qt.ControlModifier) !== 0;
                let code;
                if (named[event.key] !== undefined) {
                    code = { Named: named[event.key] };
                } else if (control && event.key >= Qt.Key_A && event.key <= Qt.Key_Z) {
                    // A chord reads the key itself; the text of Ctrl+A is a control byte.
                    code = { Char: String.fromCharCode(event.key).toLowerCase() };
                } else if (control && event.key === Qt.Key_Space) {
                    code = { Char: " " };
                } else if (event.text.length > 0 && event.text.charCodeAt(0) >= 32 && event.text.charCodeAt(0) !== 127) {
                    code = { Char: event.text[0] };
                } else {
                    return null;
                }
                return { code: code, modifiers: { control: control } };
            }
        }
    }
}
