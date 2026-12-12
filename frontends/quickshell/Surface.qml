import QtQuick
import QtQuick.Effects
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
    // There is room for one notification outside the prompt: what is showing
    // as a toast, or, in the bar, the notifications that are waiting (the
    // prompt's session on that Provider). A count says there are more.
    // The bar's lines: what is pinned (its own session), then what is waiting.
    // Each says which session it came from, since a key on it goes there.
    readonly property var pinnedCards: cardsOf(pinned.frame)
    // The line the keys are on in the bar, and whether the bar has been opened
    // out into the list. The two sessions each have a Cursor of their own; the
    // one that shows is this, so the entries carry it in place of theirs.
    property int barCursor: 0
    property bool expanded: false
    readonly property var barEntries: {
        const all = pinnedCards.filter(e => e.card).map(e => ({ card: e.card, from: "pinned" }))
            .concat(promptCards.filter(e => e.card).map(e => ({ card: e.card, from: "prompt" })));
        return all.map((e, i) => ({
            card: Object.assign({}, e.card, { cursor: i === barCursor }),
            from: e.from,
            note: "",
            heading: i === 0 || all[i - 1].from !== e.from ? (e.from === "pinned" ? "Pinned" : "Waiting") : ""
        }));
    }
    // Rows that have the Cursor's highlight: the prompt's and the opened-out bar's.
    readonly property bool listing: prompting || (barring && expanded)
    readonly property var glance: barring ? barEntries : ambientCards
    // The bar shows the first few cards of its session as lines: what is
    // pinned, which Core lists first, and then what is waiting. The window of
    // lines follows the Cursor, as the prompt's does.
    property int barStart: 0
    readonly property int barLines: expanded ? Theme.mostCards : 4
    readonly property var current: {
        const list = glance;
        if (list.length === 0) return [];
        // Ambient it is the newest, so a new one shows at once.
        if (!barring) return [list[0]];
        return list.slice(barStart, barStart + barLines);
    }
    readonly property int others: Math.max(0, glance.length - current.length)
    // The prompt shows a window of its cards that follows the Cursor.
    property int scrollStart: 0
    readonly property var shown: prompting ? promptCards.slice(scrollStart, scrollStart + Theme.mostCards) : current
    // In the bar the waiting notification is a line, not a card.
    readonly property var listed: barring ? (expanded ? current : []) : shown
    // Nothing is drawn until there is something to show: a notification, or the
    // bar or prompt having been asked for.
    readonly property bool open: typing || current.length > 0
    readonly property bool wide: open
    readonly property int targetWidth: prompting || (barring && expanded) ? Theme.width : (current.length > 0 ? 400 : 240)

    // Where the Cursor's row is, as its rows report it.
    property real cursorY: 0
    property real cursorH: 0
    // Only the prompt's rows move the highlight: a toast that was showing
    // before the prompt opened must not leave it somewhere.
    function place(y, h) { if (!listing) return; cursorY = y; cursorH = h; }
    // Whether any row now shown has the Cursor; with none there is nothing to
    // highlight, however the list got to be empty.
    readonly property bool cursorRow: listed.some(entry => entry.card && entry.card.cursor)
    // A highlight belongs to the prompt's list; none is left over from one.
    onListingChanged: if (!listing) cursorH = 0

    function followBar() {
        barCursor = Math.max(0, Math.min(barCursor, barEntries.length - 1));
        if (barCursor < barStart) barStart = barCursor;
        else if (barCursor >= barStart + barLines) barStart = barCursor - barLines + 1;
        barStart = Math.max(0, Math.min(barStart, Math.max(0, barEntries.length - barLines)));
    }

    // Up and Down in the bar go from line to line, across both sessions. A
    // waiting notification is also where that session's Cursor goes.
    function moveBar(delta) {
        if (barEntries.length === 0) return;
        // Down opens the bar out into the list; the keys move in it after.
        if (delta > 0 && !expanded) {
            expanded = true;
            followBar();
            return;
        }
        barCursor = Math.max(0, Math.min(barCursor + delta, barEntries.length - 1));
        const entry = barEntries[barCursor];
        if (entry.from === "prompt") prompt.intent({ PointAt: entry.card.key });
        followBar();
    }

    // Moves the window the least that keeps the Cursor in it.
    function follow() {
        const at = promptCards.findIndex(entry => entry.card && entry.card.cursor);
        if (at >= 0) {
            if (at < scrollStart) scrollStart = at;
            else if (at >= scrollStart + Theme.mostCards) scrollStart = at - Theme.mostCards + 1;
        }
        scrollStart = Math.max(0, Math.min(scrollStart, Math.max(0, promptCards.length - Theme.mostCards)));
    }

    // Where the pill's top is. In the bar and as a toast it is at the top; when
    // it opens for input or a mode it moves down to the top third of the
    // screen, where the eye is, and opens from there.
    property bool lowered: false
    readonly property real restingTop: 14
    readonly property real focusTop: Math.max(restingTop, Math.min(height * 0.17, height - 720))

    visible: open || pill.height > 1
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    // The whole height, so the pill can be anywhere in it; only the pill takes
    // input (the mask), and the rest belongs to what is beneath.
    anchors.top: true
    anchors.bottom: true
    implicitWidth: Theme.width + 24
    // Clicks outside the pill belong to whatever is beneath.
    mask: Region { item: pill }

    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "manifold-shell"
    WlrLayershell.keyboardFocus: typing ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    // Sections flattened the way the Rust Frontend did it: a section's cards in
    // order, and its heading before the first.
    function cardsOf(frame) {
        if (!frame) return [];
        if (!frame.sections || frame.sections.length === 0) return frame.cards.map(c => ({ card: c, heading: "", note: "" }));
        const out = [];
        const why = { NotInstalled: "not installed", NotRunning: "not running", Disabled: "disabled", TimedOut: "timed out", Failed: "failed", NotApplicable: "not applicable" };
        for (const section of frame.sections) {
            if (section.cards.length === 0 && section.unavailable)
                out.push({ card: null, heading: section.heading || "", note: "unavailable: " + (why[section.unavailable] || "") });
            section.cards.forEach((c, i) => out.push({ card: c, heading: i === 0 && section.heading ? section.heading : "", note: "" }));
        }
        return out;
    }

    // A prompt on these Providers, committing `start` first. Empty is the
    // default session.
    function openPrompt(providers, start, inPlace) {
        // From the bar's own item it opens where the bar is; as a launcher it
        // moves down to where the eye is.
        lowered = !inPlace;
        fromBar = false;
        armed = false;
        settle.stop();
        prompt.wanted = false;
        prompt.frame = null;
        scrollStart = 0;
        prompt.providers = providers === "" ? null : providers;
        prompt.start = start === "" ? null : start;
        prompt.environment = session.environmentOf();
        prompt.wanted = true;
        window.mode = "prompt";
    }

    // The bar is the time and the notifications that are waiting: the prompt's
    // session on the notifications Provider, with nothing committed.
    function openBar() {
        fromBar = false;
        armed = false;
        lowered = false;
        settle.stop();
        prompt.wanted = false;
        prompt.frame = null;
        barStart = 0;
        barCursor = 0;
        expanded = false;
        prompt.providers = "notifications";
        prompt.start = null;
        prompt.environment = session.environmentOf();
        prompt.wanted = true;
        window.mode = "bar";
    }

    // Tab on the bar's notification: the same session becomes the prompt, with
    // that notification committed, so its actions open beneath the time.
    function commitGlance(entry) {
        if (!barring || barEntries.length === 0) return;
        // A line that was tapped is the one committed, wherever the keys were.
        const chosen = entry || barEntries[Math.min(barCursor, barEntries.length - 1)];
        const tab = { code: { Named: "Tab" }, modifiers: { control: false } };
        if (chosen.from === "pinned") {
            // A pin lives in another session, so the prompt is opened on it, with
            // the line pointed at and then committed.
            openPrompt("pins", "", true);
            fromBar = true;
            prompt.intent({ PointAt: chosen.card.key });
            prompt.press(tab);
            return;
        }
        prompt.intent({ PointAt: chosen.card.key });
        fromBar = true;
        armed = false;
        mode = "prompt";
        prompt.press(tab);
    }

    // An item opened from the bar is the bar's own: it grows from the line it
    // was on, and going back (Escape, or Backspace over its chip) shrinks to the
    // bar again, on the same line and as open or closed as it was. The prompt is
    // only a launcher when nothing was committed from the bar.
    property bool fromBar: false
    property bool armed: false
    function checkReturn() {
        if (!fromBar || !prompting || !prompt.frame) return;
        const committed = prompt.frame.tokens.length - prompt.frame.pinned;
        if (committed > 0) armed = true;
        else if (armed) backToBar();
    }
    function backToBar() {
        const line = barCursor, open = expanded;
        openBar();
        barCursor = line;
        expanded = open;
    }

    // Held cycling: any binding that holds a modifier and presses a key again
    // and again to go round a list, and lets go to take what it is on. The shell
    // knows nothing of what the list is. It opens a prompt on `providers`,
    // committing `start` (Core says where the Cursor begins: for the running
    // windows, on the one before this), goes to the next card for each further
    // press (and from the last to the first), and on release activates the one
    // it is on. Which keys, which list and which modifier are the compositor's
    // binds; Super+Tab on `apps #running` is one of them.
    property bool cycling: false
    function cycle(providers, start, forward) {
        if (!cycling) {
            cycling = true;
            openPrompt(providers, start);
            // The first press shows where it begins; backwards, from the end.
            if (!forward) prompt.intent("CursorPrevious");
            return;
        }
        prompt.intent(forward ? "CursorNext" : "CursorPrevious");
    }

    // The modifier let go. A cycle takes the card it is on. Otherwise a lone tap
    // of Super opens the bar, and another closes it; after a prompt was opened
    // by a chord it does nothing, so letting go of Super+P does not close it.
    function released() {
        const chorded = chording;
        chording = false;
        if (cycling) {
            cycling = false;
            prompt.intent("Activate");
        } else if (chorded) {
            // Super was held for a chord that has already done its work.
            return;
        } else if (typing) {
            // A tap on an open bar or prompt closes it, so there is always a
            // way out that does not need the keyboard to have arrived.
            close();
        } else {
            openBar();
        }
    }
    // Set when the compositor opened something with Super held, so the release
    // that ends that chord is not taken for a tap. Cleared by that release.
    property bool chording: false

    function close() {
        cycling = false;
        fromBar = false;
        expanded = false;
        window.mode = "ambient";
        prompt.wanted = false;
        // It closes where it is, and goes back up once it has gone.
        if (lowered) settle.restart();
    }
    Timer { id: settle; interval: Theme.grow + 60; onTriggered: window.lowered = false }

    // What leases are held is what is on screen, so a card that is not shown is
    // not being kept live (§6.2).
    // What each session is told is on screen: in the prompt its window of
    // cards, in the bar the lines that came from it.
    function reportBars() {
        if (barring) {
            reportVisible(prompt, current.filter(e => e.from === "prompt"));
            reportVisible(pinned, current.filter(e => e.from === "pinned"));
        } else {
            reportVisible(prompt, shown);
        }
    }

    function reportVisible(sess, list) {
        sess.report(list.filter(entry => entry.card).map(entry => entry.card.key));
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
        onFramed: window.reportVisible(ambient, window.barring ? [] : window.current)
        onGone: reconnect.restart()
    }

    Timer {
        id: reconnect
        interval: 3000
        onTriggered: { ambient.wanted = false; ambient.wanted = true; }
    }

    // What is pinned, listed while the bar is up and no longer.
    Session {
        id: pinned
        role: "Pinned"
        providers: "pins"
        wanted: window.barring
        onFramed: { window.followBar(); window.reportBars(); }
    }

    Session {
        id: prompt
        role: "Launcher"
        onFramed: { window.follow(); window.followBar(); window.reportBars(); window.checkReturn(); }
        onGone: window.close()
    }

    // How the compositor reaches the shell. `bar` is the Super tap: it opens the
    // bar, and a second tap closes it. The others are the old bindings.
    IpcHandler {
        target: "manifold"
        function cycle(providers: string, start: string, forward: bool): void { window.chording = true; window.cycle(providers, start, forward); }
        function released(): void { window.released(); }
        function bar(): void { window.typing ? window.close() : window.openBar(); }
        function open(providers: string, start: string): void { window.chording = true; window.openPrompt(providers, start); }
        function close(): void { window.close(); }
        function toggle(): void { window.chording = true; window.prompting ? window.close() : window.openPrompt("", ""); }
    }

    // The pill. One rectangle that is whatever size its content needs.
    Rectangle {
        id: pill
        // Every position and size is a whole number of pixels, always: text at
        // a fraction of a pixel is redrawn differently from frame to frame and
        // seems to wobble as it moves.
        property real goalWidth: window.open ? window.targetWidth : 0
        property real goalHeight: window.open ? column.implicitHeight + 2 * Theme.padding : 0
        property real goalTop: window.lowered ? window.focusTop : window.restingTop
        // From nothing outwards: closed it has no size, and it opens in both
        // directions at once from its top centre, round until it has room to be
        // less so.
        Behavior on goalWidth { NumberAnimation { duration: Theme.grow; easing.type: Easing.OutCubic } }
        Behavior on goalHeight { NumberAnimation { duration: Theme.grow; easing.type: Easing.OutCubic } }
        // It travels only when it is already there; opening, it appears in place.
        Behavior on goalTop { enabled: pill.height > 24; NumberAnimation { duration: Theme.grow; easing.type: Easing.OutCubic } }
        width: Math.round(goalWidth)
        height: Math.round(goalHeight)
        x: Math.round((parent.width - width) / 2)
        y: Math.round(goalTop)
        // The corner a pill with room would have, eased where it changes; the
        // radius itself follows the height so it is never rounder than it fits.
        property real roundest: window.barring && window.current.length === 0 ? Theme.pillRadius : Theme.radius + 4
        Behavior on roundest { NumberAnimation { duration: Theme.grow } }
        radius: Math.min(height / 2, roundest)
        color: Theme.background

        // Content is clipped to the pill's rounded shape, not its bounding box,
        // so nothing shows square at the corners while it opens.
        Rectangle { id: shape; anchors.fill: parent; radius: pill.radius; visible: false; layer.enabled: true }
        Item {
            id: inner
            anchors.fill: parent
            // Always through a layer: text drawn straight onto a translucent
            // surface gets coloured (subpixel) fringes, and drawn through one
            // only while moving it would change look as it settles. A layer is
            // plain greyscale throughout.
            layer.enabled: true
            layer.effect: MultiEffect { maskEnabled: true; maskSource: shape }
            // One highlight that slides to the Cursor's row, so moving is seen.
            Rectangle {
                id: highlight
                x: column.x
                width: column.width
                y: window.cursorY
                height: window.cursorH
                radius: Theme.radius - 2
                color: Theme.cursor
                opacity: window.listing && window.cursorRow && window.cursorH > 0 ? 1 : 0
                // It slides between rows, and is simply there when the pill opens.
                Behavior on y { enabled: highlight.opacity === 1; NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
                Behavior on height { NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
                // It fades in with its row, and goes the moment the row does,
                // or it would hang in the air where the list was.
                Behavior on opacity { enabled: window.cursorRow; NumberAnimation { duration: Theme.animate } }
            }

            Column {
                id: column
                // Laid out at its final width and centred, so the pill grows around
                // it and reveals it: nothing reflows while it opens.
                x: Math.round((window.width - window.targetWidth) / 2) + Theme.padding - pill.x
                y: Theme.padding
                width: window.targetWidth - 2 * Theme.padding
                spacing: 8
                opacity: window.open ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: window.open ? Theme.grow : Theme.animate; easing.type: Easing.InQuad } }

                // The bar: the time, and the few things worth a glance.
                Item {
                    id: clockRow
                    // The bar is the root everything grows from: it stays the top
                    // row when the prompt opens beneath it.
                    visible: window.typing
                    width: parent.width
                    height: visible ? 28 : 0
                    SystemClock { id: clock; precision: SystemClock.Minutes }
                    Text {
                        renderType: Text.NativeRendering
                        font.hintingPreference: Font.PreferFullHinting
                        anchors.centerIn: parent
                        text: Qt.formatDateTime(clock.date, Theme.timeFormat)
                        textFormat: Text.PlainText
                        color: Theme.text
                        font.family: Theme.family
                        font.pixelSize: 18
                        font.bold: true
                    }
                }

                // What the prompt adds to the bar arrives as it grows: the Entry,
                // panel, list and hints fade in as the pill opens beneath the time.
                Entry {
                    visible: opacity > 0
                    opacity: window.prompting ? 1 : 0
                    Behavior on opacity { NumberAnimation { duration: Theme.grow } }
                    width: parent.width
                    frame: prompt.frame
                }

                Panel {
                    visible: window.prompting && panel !== null
                    width: parent.width
                    height: visible ? implicitHeight : 0
                    panel: window.prompting && prompt.frame ? prompt.frame.panel : null
                }

                // The bar's notification: one line, and Tab commits it.
                Repeater {
                    model: window.barring && !window.expanded ? window.current : []
                    delegate: Glance {
                        required property var modelData
                        required property int index
                        width: column.width
                        card: modelData.card
                        // The count of what is not shown goes on the last line.
                        others: index === window.current.length - 1 ? window.others : 0
                        dim: window.current.length > 1 && !modelData.card.cursor
                        onPicked: window.commitGlance(modelData)
                    }
                }

                Repeater {
                    id: cards
                    model: window.listed
                    delegate: CardRow {
                        required property var modelData
                        width: column.width
                        card: modelData.card
                        note: modelData.note
                        heading: modelData.heading
                        onCursorAt: (y, h) => window.place(y + column.y, h)
                        enabled: modelData.card !== null
                        onPicked: {
                            const sess = modelData.from === "pinned" ? pinned : (window.typing ? prompt : ambient);
                            sess.intent({ PointAt: modelData.card.key });
                            sess.intent("Activate");
                        }
                    }
                }

                Hints {
                    visible: window.prompting && hints.length > 0
                    width: parent.width
                    hints: prompt.frame && prompt.frame.hints ? prompt.frame.hints : []
                    opacity: window.prompting ? 1 : 0
                    Behavior on opacity { NumberAnimation { duration: Theme.grow } }
                }
            }

            // That there are more notifications than the one shown.
            Text {
                renderType: Text.NativeRendering
                font.hintingPreference: Font.PreferFullHinting
                visible: window.others > 0 && !window.prompting && !window.barring
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: 8
                text: "+" + window.others
                textFormat: Text.PlainText
                color: Theme.muted
                font.family: Theme.family
                font.pixelSize: 10
            }

        }
        // The bar is waited in only a while; the keyboard is not kept for it.
        Timer {
            id: idle
            interval: 6000
            running: window.barring && !window.expanded
            repeat: false
            onTriggered: window.close()
        }

        // The keyboard, whenever the shell has it.
        FocusScope {
            anchors.fill: parent
            focus: window.typing
            Keys.onPressed: event => {
                const key = keyOf(event);
                if (!key) return;
                idle.restart();
                event.accepted = true;
                if (window.prompting) prompt.press(key);
                else chord(key);
            }

            // In the bar a key is a chord, an arrow in what is current, or the
            // start of typing.
            function chord(key) {
                const code = key.code;
                if (code.Named === "Escape") {
                    // The list closes back to the bar before the bar closes.
                    if (window.expanded) { window.expanded = false; window.followBar(); } else window.close();
                    return;
                }
                if (code.Named === "Tab") { window.commitGlance(null); return; }
                if (code.Named === "Enter" && window.barEntries.length > 0
                    && window.barEntries[Math.min(window.barCursor, window.barEntries.length - 1)].from === "pinned") {
                    // A pin has nothing to run by default: Enter opens it, as Tab does.
                    window.commitGlance(null);
                    return;
                }
                if (code.Named === "Down") { window.moveBar(1); return; }
                if (code.Named === "Up") { window.moveBar(-1); return; }
                if (code.Named !== undefined) {
                    prompt.press(key);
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
