import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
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
    // What the bar listed when an item was opened from it. Coming back shows this
    // at once, so the bar is there as the item closes and not after, and the line
    // is where it was; it gives way to the sessions' own once both have answered.
    property var snapshot: null
    readonly property bool liveReady: pinned.frame !== null && prompt.frame !== null && barring
    readonly property var liveEntries: pinnedCards.filter(e => e.card).map(e => ({ card: e.card, from: "pinned" }))
        .concat(promptCards.filter(e => e.card).map(e => ({ card: e.card, from: "prompt" })))
    onLiveReadyChanged: if (liveReady) snapshot = null
    readonly property var barEntries: {
        const all = snapshot !== null ? snapshot : liveEntries;
        return all.map((e, i) => ({
            card: Object.assign({}, e.card, { cursor: i === barCursor }),
            from: e.from,
            note: "",
            heading: ""
        }));
    }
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
    // Three lists, each its own so that one closes while another opens.
    readonly property var promptList: prompting ? shown : []
    readonly property var barList: barring && expanded ? current : []
    readonly property var toastList: typing ? [] : current
    property var heldPromptList: []
    onPromptListChanged: if (promptList.length > 0) heldPromptList = promptList
    property var heldBarList: []
    onBarListChanged: if (barList.length > 0) heldBarList = barList
    property var heldToastList: []
    onToastListChanged: if (toastList.length > 0) heldToastList = toastList
    // Nothing is drawn until there is something to show: a notification, or the
    // bar or prompt having been asked for.
    // The bar waits for what it lists, a moment at most, so it opens once, at
    // the size it will be, and not as a pill that grows a line at a time as each
    // session answers.
    property bool waited: false
    // It opens when both sessions have answered and what they list has stopped
    // changing for a moment (their cards follow their first frame), or when
    // 200 ms have gone, whichever is first.
    readonly property bool barKnown: !barring || waited
    Timer { id: patience; interval: 200; onTriggered: window.waited = true }
    Timer { id: quiet; interval: 16; onTriggered: if (pinned.ready && prompt.ready) window.waited = true }
    onLiveEntriesChanged: if (barring && !waited) quiet.restart()
    readonly property bool open: typing ? barKnown : current.length > 0
    readonly property bool wide: open
    readonly property int targetWidth: prompting || (barring && expanded) ? Theme.width : (current.length > 0 ? 400 : 240)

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

    // Always mapped. Mapping a layer surface, and the keyboard grab with it, is
    // a round trip to the compositor that would otherwise come after every press;
    // closed, the pill has no size, so the input region is empty and the screen
    // beneath is untouched.
    visible: true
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
        if (!inPlace) heldFrame = null;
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
    // Super going down is not yet a tap: it may be the start of a chord. But
    // a tap is the commonest thing it is, and the bar's sessions take longer to
    // answer than a tap does to finish, so they are brought up on the press,
    // out of sight, and the release only has to show them. A press that turns
    // out to be a chord, or to go nowhere, lets them go again.
    property bool warm: false
    function prewarm() {
        // A press begins a new gesture: whatever chord the last one was is over.
        chording = false;
        if (typing) return;
        warm = true;
        warmth.restart();
        if (!prompt.wanted) {
            prompt.providers = "notifications";
            prompt.start = null;
            prompt.environment = session.environmentOf();
            prompt.wanted = true;
        }
    }
    Timer {
        id: warmth
        interval: 1500
        onTriggered: { window.warm = false; if (!window.typing) prompt.wanted = false; }
    }

    function openBar() {
        snapshot = null;
        fromBar = false;
        armed = false;
        lowered = false;
        settle.stop();
        barStart = 0;
        barCursor = 0;
        expanded = false;
        // Already up from the press: keep it, and open at once if it has answered.
        const kept = warm && !typing && prompt.wanted && prompt.providers === "notifications";
        if (!kept) {
            prompt.wanted = false;
            prompt.frame = null;
            prompt.providers = "notifications";
            prompt.start = null;
            prompt.environment = session.environmentOf();
            prompt.wanted = true;
        }
        waited = kept && pinned.ready && prompt.ready;
        patience.restart();
        quiet.restart();
        // The mode first: the pinned session is wanted while warm or barring,
        // and must not be let go between the two.
        window.mode = "bar";
        warm = false;
        warmth.stop();
    }

    // Tab on the bar's notification: the same session becomes the prompt, with
    // that notification committed, so its actions open beneath the time.
    function commitGlance(entry) {
        if (!barring || barEntries.length === 0) return;
        // A line that was tapped is the one committed, wherever the keys were.
        const chosen = entry || barEntries[Math.min(barCursor, barEntries.length - 1)];
        snapshot = barEntries.map(e => ({ card: e.card, from: e.from }));
        heldFrame = null;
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
    // What the item showed, kept while it closes, so its sections shrink with
    // what they showed in them instead of emptying first.
    property var heldFrame: null
    // Escape, or Backspace over its chip, on an item that came from the bar.
    function interceptBack(key) {
        if (!fromBar || !prompting || !prompt.frame) return false;
        const committed = prompt.frame.tokens.length - prompt.frame.pinned;
        const named = key.code.Named;
        if (committed === 1 && (named === "Escape" || (named === "Backspace" && prompt.frame.tail === ""))) {
            backToBar();
            return true;
        }
        return false;
    }
    // What the bar showed, kept while it closes.
    property var heldGlance: []
    onCurrentChanged: if (barring) heldGlance = current
    function checkReturn() {
        if (!fromBar || !prompting || !prompt.frame) return;
        const committed = prompt.frame.tokens.length - prompt.frame.pinned;
        if (committed > 0) armed = true;
        else if (armed) backToBar();
    }
    function backToBar() {
        const line = barCursor, open = expanded, kept = snapshot;
        openBar();
        snapshot = kept;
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
    // The tap arrives twice when both ways of saying it are bound (the global
    // shortcut, and the program that asks over ipc); the second is the same tap.
    property double lastRelease: 0
    function released() {
        const now = Date.now();
        if (now - lastRelease < 300) return;
        lastRelease = now;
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
        warm = false;
        warmth.stop();
        snapshot = null;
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
        wanted: window.barring || window.warm
        onFramed: { window.followBar(); window.reportBars(); }
    }

    Session {
        id: prompt
        role: "Launcher"
        onFramed: { if (window.prompting && prompt.frame) window.heldFrame = prompt.frame; window.follow(); window.followBar(); window.reportBars(); window.checkReturn(); }
        onGone: window.close()
    }

    // Super, straight from the compositor: no program is started to say it
    // (`quickshell ipc` is a process per press), and going down and coming up
    // are told apart by the protocol itself. The bind is the compositor's:
    // `global, manifold:super` on Super_L.
    GlobalShortcut {
        appid: "manifold"
        name: "super"
        description: "A tap of Super opens the bar"
        onPressed: window.prewarm()
        onReleased: window.released()
    }

    // How the compositor reaches the shell. `bar` is the Super tap: it opens the
    // bar, and a second tap closes it. The others are the old bindings.
    IpcHandler {
        target: "manifold"
        function cycle(providers: string, start: string, forward: bool): void { window.chording = true; window.cycle(providers, start, forward); }
        function released(): void { window.released(); }
        function pressed(): void { window.prewarm(); }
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
        Behavior on goalWidth { NumberAnimation { duration: Theme.grow; easing.type: Easing.OutQuart } }
        // It grows from nothing and shrinks to nothing itself; between those its
        // sections open and close by their own heights, and it follows them.
        Behavior on goalHeight { enabled: pill.height < 40 || !window.open; NumberAnimation { duration: Theme.grow; easing.type: Easing.OutQuart } }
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
            Column {
                id: column
                // Laid out at its final width and centred, so the pill grows around
                // it and reveals it: nothing reflows while it opens.
                x: Math.round((window.width - window.targetWidth) / 2) + Theme.padding - pill.x
                y: Theme.padding
                width: window.targetWidth - 2 * Theme.padding
                spacing: 0
                readonly property bool settled: pill.height >= 40 && window.open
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

                // What the prompt adds to the bar arrives as it grows, and goes
                // as it shrinks: each section opens and closes by its height.
                Reveal {
                    shown: window.prompting
                    gap: window.typing ? 8 : 0
                    Entry {
                        width: parent.width
                        frame: window.heldFrame
                    }
                }

                Reveal {
                    shown: window.prompting && window.heldFrame !== null && window.heldFrame.panel !== null
                    gap: 8
                    Panel {
                        width: parent.width
                        height: implicitHeight
                        panel: window.heldFrame ? window.heldFrame.panel : null
                    }
                }

                // The bar's lines: what is pinned and standing, then what is
                // waiting. Tab takes the one the keys are on.
                Reveal {
                    shown: window.barring && !window.expanded
                    gap: window.typing ? 8 : 0
                    Column {
                        width: parent.width
                        spacing: 8
                        Repeater {
                            model: window.heldGlance
                            delegate: Glance {
                                required property var modelData
                                required property int index
                                width: parent.width
                                card: modelData.card
                                // The count of what is not shown goes on the last line.
                                others: index === window.heldGlance.length - 1 ? window.others : 0
                                dim: window.heldGlance.length > 1 && !modelData.card.cursor
                                onPicked: window.commitGlance(modelData)
                            }
                        }
                    }
                }

                Reveal {
                    shown: window.promptList.length > 0
                    gap: window.typing ? 8 : 0
                    Cards {
                        entries: window.heldPromptList
                        onPicked: entry => {
                            prompt.intent({ PointAt: entry.card.key });
                            prompt.intent("Activate");
                        }
                    }
                }

                Reveal {
                    shown: window.barList.length > 0
                    gap: 8
                    Cards {
                        entries: window.heldBarList
                        onPicked: entry => {
                            const sess = entry.from === "pinned" ? pinned : prompt;
                            sess.intent({ PointAt: entry.card.key });
                            sess.intent("Activate");
                        }
                    }
                }

                Reveal {
                    shown: window.toastList.length > 0
                    gap: 0
                    Cards {
                        entries: window.heldToastList
                        highlighted: false
                        onPicked: entry => {
                            ambient.intent({ PointAt: entry.card.key });
                            ambient.intent("Activate");
                        }
                    }
                }

                Reveal {
                    shown: window.prompting && window.heldFrame !== null && window.heldFrame.hints && window.heldFrame.hints.length > 0
                    gap: 8
                    Hints {
                        width: parent.width
                        hints: window.heldFrame && window.heldFrame.hints ? window.heldFrame.hints : []
                    }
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
            // The bar lets go by itself. So does anything open whose session is
            // not up (the daemon restarted, or has not answered): with no frame
            // there is nothing for a key to act on, and it must not stay.
            running: (window.barring && !window.expanded) || (window.typing && !prompt.ready)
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
                // Escape never depends on the daemon: with no session to ask,
                // it closes here, so the shell can always be got out of.
                if (key.code.Named === "Escape" && window.typing && !prompt.ready) { window.close(); return; }
                if (window.interceptBack(key)) return;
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
