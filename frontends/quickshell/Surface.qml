import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Wayland
import "logic.js" as Logic

// The one surface. It is not a toast corner and a bar and a launcher: it is a
// single control surface reflecting Manifold, and it changes shape as what
// Manifold has to show changes. It has three states, and which one it is in is
// only about who has the keyboard:
//
//   ambient: what Core says is current (the notifications still showing). No
//            keyboard; clicks outside the pill belong to whatever is beneath.
//   bar:     explicitly summoned. The pill has the keyboard and waits for a
//            chord (a preset's key): one key chooses a mode, space is the standard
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
    onTypingChanged: if (!typing) interaction.stop()

    function interacted() {
        if (typing) interaction.restart();
    }
    Timer {
        id: interaction
        interval: 60000
        onTriggered: if (window.typing) window.close()
    }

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
    // Which item that line is, so a list that changes under it keeps it.
    property var barPick: null
    property bool expanded: false
    // What the bar listed when an item was opened from it. Coming back shows this
    // at once, so the bar is there as the item closes and not after, and the line
    // is where it was; it gives way to the sessions' own once both have answered.
    property var snapshot: null
    readonly property bool liveReady: pinned.frame !== null && prompt.frame !== null && barring
    // A saved query the config put in the bar (`bar = true` on a preset). It is
    // not waited for: what it lists arrives between the others when it does,
    // and the line the keys are on is followed by item.
    readonly property var barPreset: presets.find(preset => preset.bar) || null
    readonly property var standingCards: barring && standing.frame !== null
        ? cardsOf(standing.frame).filter(e => e.card).slice(0, 3) : []
    readonly property var liveEntries: pinnedCards.filter(e => e.card).map(e => ({ card: e.card, from: "pinned" }))
        .concat(standingCards.map(e => ({ card: e.card, from: "standing" })))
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
    // bar or prompt having been asked for. Asked for, it is drawn at once, with
    // the clock; what it lists arrives beneath as each session answers (§1.2).
    readonly property bool open: typing || current.length > 0
    readonly property bool wide: open
    readonly property int targetWidth: prompting || (barring && expanded) ? Theme.width : (current.length > 0 ? 400 : 240)

    function followBar() {
        const at = Logic.follow(barEntries, barPick, barCursor);
        barCursor = at.index;
        barPick = at.pick;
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
        barPick = Logic.pickOf(entry);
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
    // closed, the input region is empty even during the fade, so the screen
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
    mask: Region { item: hitArea }
    Item {
        id: hitArea
        x: pill.x
        y: pill.y
        width: window.open ? pill.width : 0
        height: window.open ? pill.height : 0
    }

    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "manifold-shell"
    WlrLayershell.keyboardFocus: typing ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    // Sections flattened the way the Rust Frontend did it: a section's cards in
    // order, and its heading before the first.
    function cardsOf(frame) {
        if (!frame) return [];
        if (!frame.sections || frame.sections.length === 0) return frame.cards.map(c => ({ card: c, heading: "", note: "" }));
        const out = [];
        for (const section of frame.sections) {
            if (section.cards.length === 0 && section.unavailable)
                out.push({ card: null, heading: section.heading || "", note: "unavailable: " + Logic.why(section.unavailable) });
            section.cards.forEach((c, i) => out.push({ card: c, heading: i === 0 && section.heading ? section.heading : "", note: "" }));
        }
        return out;
    }

    // The ways in that have names, as the daemon last gave them: its defaults
    // and the config's (§14). A key after the bar and a compositor binding both
    // choose from these.
    property var presets: []
    function openPreset(preset) {
        openPrompt(preset.providers, preset.start, false, preset.attach);
        if (preset.step) prompt.intent("CursorNext");
    }

    // A prompt on these Providers, committing `start` first. Empty is the
    // default session.
    function openPrompt(providers, start, inPlace, attach) {
        // From the bar's own item it opens where the bar is; as a launcher it
        // moves down to where the eye is.
        lowered = !inPlace;
        if (!inPlace) heldFrame = null;
        cycling = false;
        fromBar = false;
        settle.stop();
        prompt.wanted = false;
        prompt.frame = null;
        scrollStart = 0;
        prompt.providers = providers === "" ? null : providers;
        prompt.start = start === "" ? null : start;
        prompt.attach = attach === true;
        prompt.environment = session.environmentOf();
        prompt.wanted = true;
        window.mode = "prompt";
    }

    // The bar is the time and the notifications that are waiting: the prompt's
    // session on the notifications Provider, with nothing committed.
    function openBar() {
        snapshot = null;
        cycling = false;
        fromBar = false;
        lowered = false;
        settle.stop();
        barStart = 0;
        barCursor = 0;
        barPick = null;
        expanded = false;
        prompt.wanted = false;
        prompt.frame = null;
        prompt.providers = "notifications";
        prompt.start = null;
        prompt.attach = false;
        prompt.environment = session.environmentOf();
        // The mode first: the pinned session is wanted while barring.
        window.mode = "bar";
        prompt.wanted = true;
    }

    // Tab on the bar's notification: the same session becomes the prompt, with
    // that notification committed, so its actions open beneath the time.
    function commitGlance(entry) {
        if (!barring || barEntries.length === 0) return;
        // A line that was tapped is the one committed, wherever the keys were.
        const chosen = entry || barEntries[Math.min(barCursor, barEntries.length - 1)];
        snapshot = barEntries.map(e => ({ card: e.card, from: e.from }));
        heldFrame = null;
        const commit = { On: { card: chosen.card.key, then: "Complete" } };
        if (chosen.from !== "prompt") {
            // It lives in another session, so the prompt is opened on it.
            const at = chosen.from === "pinned" ? { providers: "pins", start: "" } : barPreset;
            openPrompt(at.providers, at.start, true);
            fromBar = true;
            prompt.intent(commit);
            return;
        }
        prompt.intent(commit);
        fromBar = true;
        mode = "prompt";
    }

    // Enter on the bar's line: its default action, or its actions. A pin has
    // nothing to run by default, so it opens as Tab does.
    function activateGlance() {
        if (barEntries.length === 0) return;
        const chosen = barEntries[Math.min(barCursor, barEntries.length - 1)];
        if (chosen.from === "pinned") commitGlance(chosen);
        else if (chosen.from === "standing") {
            // Its default is run by the prompt, opened on the same query, so
            // that whatever it shows next has somewhere to be shown.
            snapshot = barEntries.map(e => ({ card: e.card, from: e.from }));
            openPrompt(barPreset.providers, barPreset.start, true);
            fromBar = true;
            prompt.intent({ On: { card: chosen.card.key, then: "Activate" } });
        } else prompt.intent({ On: { card: chosen.card.key, then: "Activate" } });
    }

    // An item opened from the bar is the bar's own: it grows from the line it
    // was on, and going back (Escape, or Backspace over its chip) shrinks to the
    // bar again, on the same line and as open or closed as it was. The prompt is
    // only a launcher when nothing was committed from the bar.
    property bool fromBar: false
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
    onCurrentChanged: if (barring && current.length > 0) heldGlance = current
    // Once everything asked has been answered, a session that was opened on an
    // item and has nothing committed is not on that item: it was backed out of,
    // or it had gone before it could be committed. Either way what would show is
    // the list under the bar, which is not a screen of its own.
    function checkReturn() {
        if (!fromBar || !prompting || !prompt.frame || !prompt.settled()) return;
        if (prompt.frame.tokens.length === prompt.frame.pinned) backToBar();
    }
    function backToBar() {
        const line = barCursor, pick = barPick, open = expanded, kept = snapshot;
        openBar();
        snapshot = kept;
        barPick = pick;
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
            openPrompt(providers, start);
            cycling = true;
        }
        prompt.intent(forward ? "CursorNext" : "CursorPrevious");
    }

    // Hyprland may deliver a modifier release after any chord. It only
    // confirms an active cycle and can never open a surface or take focus.
    function finishCycle() {
        if (!cycling) return;
        cycling = false;
        prompt.intent("Activate");
    }

    function toggleBar() {
        if (typing) close();
        else openBar();
    }

    function close() {
        snapshot = null;
        cycling = false;
        fromBar = false;
        expanded = false;
        window.mode = "ambient";
        prompt.wanted = false;
        // It closes where it is, and goes back up once it has gone.
        if (lowered) settle.restart();
    }
    Timer { id: settle; interval: Theme.dismiss; onTriggered: window.lowered = false }

    // What leases are held is what is on screen, so a card that is not shown is
    // not being kept live (§6.2).
    // What each session is told is on screen: in the prompt its window of
    // cards, in the bar the lines that came from it.
    function reportBars() {
        if (barring) {
            reportVisible(prompt, current.filter(e => e.from === "prompt"));
            reportVisible(pinned, current.filter(e => e.from === "pinned"));
            reportVisible(standing, current.filter(e => e.from === "standing"));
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
        // It does not change while the shell runs, so it is encoded once.
        property var encoded: null
        function environmentOf() {
            if (encoded === null) encoded = encode(environ.text());
            return encoded;
        }
        function encode(text) {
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
        // Up from login, so a binding pressed before the bar was ever opened
        // finds its preset.
        learns: true
        onPresets: list => window.presets = list
        providers: "notifications"
        start: window.quiet ? "#toast #critical" : "#toast"
        wanted: true
        onFramed: window.reportVisible(ambient, window.barring ? [] : window.current)
        onGone: reconnect.restart()
    }

    Timer {
        id: reconnect
        interval: 3000
        onTriggered: { ambient.wanted = false; ambient.wanted = true; }
    }

    // Do not disturb: only what is critical is shown unasked. Nothing is lost,
    // since the history is the daemon's and the bar lists all of it. A session
    // says what it starts with once, so it is opened again.
    property bool quiet: false
    onQuietChanged: { ambient.wanted = false; ambient.wanted = true; }

    // What is pinned, listed while the bar is up and no longer.
    Session {
        id: pinned
        role: "Pinned"
        providers: "pins"
        wanted: window.barring
        onFramed: { window.followBar(); window.reportBars(); }
    }

    // Listed while the bar is up and no longer, so its leases are too.
    Session {
        id: standing
        role: "Standing"
        providers: window.barPreset ? window.barPreset.providers || null : null
        start: window.barPreset ? window.barPreset.start || null : null
        wanted: window.barring && window.barPreset !== null
        onFramed: { window.followBar(); window.reportBars(); }
    }

    Session {
        id: prompt
        learns: true
        onPresets: list => window.presets = list
        role: "Launcher"
        onFramed: { if (window.prompting && prompt.frame) window.heldFrame = prompt.frame; window.follow(); window.followBar(); window.reportBars(); window.checkReturn(); }
        onGone: window.close()
    }

    // An explicit shortcut can summon the bar on press (§9.1).
    GlobalShortcut {
        appid: "manifold"
        name: "bar"
        description: "Toggle the Manifold bar"
        onPressed: window.toggleBar()
    }

    // This release is a separate shortcut: Hyprland sends it only after
    // confirming a tap. The switcher's raw modifier release cannot summon us.
    GlobalShortcut {
        appid: "manifold"
        name: "bar-tap"
        description: "Toggle the Manifold bar after a lone Super tap"
        onReleased: window.toggleBar()
    }

    // Keep the modifier callback solely for held cycling.
    GlobalShortcut {
        appid: "manifold"
        name: "super"
        description: "Finish an active Manifold switcher cycle"
        onReleased: window.finishCycle()
    }

    // Hyprland reports the press without consuming it. The input mask still
    // sends the original click straight to the surface under the pointer (§9.3).
    GlobalShortcut {
        appid: "manifold"
        name: "pointer-press"
        description: "Dismiss Manifold on an outside click"
        onPressed: {
            if (window.typing && !pillHover.hovered) window.close();
            else window.interacted();
        }
    }

    // The compositor can also summon and dismiss the surface through IPC.
    IpcHandler {
        target: "manifold"
        function cycle(providers: string, start: string, forward: bool): void { window.cycle(providers, start, forward); }
        function released(): void { window.finishCycle(); }
        function bar(): void { window.toggleBar(); }
        function open(providers: string, start: string): void { window.openPrompt(providers, start); }
        function preset(name: string): void {
            const found = window.presets.find(p => p.name === name);
            if (!found) return console.warn("manifold: no preset is called " + name);
            window.openPreset(found);
        }
        // "on", "off", or anything else to change over. Answers with what it is.
        function quiet(mode: string): string {
            window.quiet = mode === "on" ? true : mode === "off" ? false : !window.quiet;
            return window.quiet ? "on" : "off";
        }
        function close(): void { window.close(); }
        function toggle(): void { window.prompting ? window.close() : window.openPrompt("", ""); }
    }

    // The pill. One rectangle that is whatever size its content needs.
    Rectangle {
        id: pill
        HoverHandler { id: pillHover }

        // Every position and size is a whole number of pixels, always: text at
        // a fraction of a pixel is redrawn differently from frame to frame and
        // seems to wobble as it moves.
        // Hold the last rendered frame and its dimensions through dismissal.
        // Input and sessions can close immediately without emptying the fade.
        property real presence: window.open ? 1 : 0
        Behavior on presence {
            id: transition
            NumberAnimation {
                duration: transition.targetValue ? Theme.grow : Theme.dismiss
                easing.type: transition.targetValue ? Easing.OutCubic : Easing.InQuad
            }
        }
        opacity: presence
        visible: window.open || presence > 0
        property real goalWidth: 0
        property real goalHeight: 0
        Binding on goalWidth {
            when: window.open
            value: window.targetWidth
            restoreMode: Binding.RestoreNone
        }
        Binding on goalHeight {
            when: window.open
            value: column.implicitHeight + 2 * Theme.padding
            restoreMode: Binding.RestoreNone
        }
        property real goalTop: window.lowered ? window.focusTop : window.restingTop
        Behavior on goalWidth { enabled: pill.presence > 0 && window.open; NumberAnimation { duration: Theme.grow; easing.type: Easing.OutCubic } }
        Behavior on goalTop { enabled: pill.presence > 0 && window.open; NumberAnimation { duration: Theme.grow; easing.type: Easing.OutCubic } }
        width: Math.round(goalWidth)
        height: Math.round(goalHeight)
        x: Math.round((parent.width - width) / 2)
        y: Math.round(goalTop - 8 * (1 - presence))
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
            layer.live: window.open
            layer.effect: MultiEffect { maskEnabled: true; maskSource: shape }
            Column {
                id: column
                // Laid out at its final width and centred, so the pill grows around
                // it and reveals it: nothing reflows while it opens.
                x: Math.round((window.width - window.targetWidth) / 2) + Theme.padding - pill.x
                y: Theme.padding
                width: window.targetWidth - 2 * Theme.padding
                spacing: 0
                readonly property bool settled: pill.presence > 0 && window.open

                // The bar: the time, and the few things worth a glance.
                Item {
                    id: clockRow
                    // The bar is the root everything grows from: it stays the top
                    // row when the prompt opens beneath it.
                    visible: window.typing
                    width: parent.width
                    height: visible ? 28 : 0
                    SystemClock { id: clock; precision: SystemClock.Minutes }
                    // Said where the time is, so quiet is not mistaken for
                    // nothing having happened.
                    Text {
                        renderType: Text.NativeRendering
                        anchors.left: parent.left
                        anchors.leftMargin: 16
                        anchors.verticalCenter: parent.verticalCenter
                        visible: window.quiet
                        text: "\uf1f6"
                        textFormat: Text.PlainText
                        color: Theme.muted
                        font.family: Theme.family
                        font.pixelSize: 14
                        Accessible.role: Accessible.StaticText
                        Accessible.name: "Do not disturb"
                    }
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
                    shown: window.barring && !window.expanded && window.current.length > 0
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
                                onPicked: { window.interacted(); window.commitGlance(modelData); }
                            }
                        }
                    }
                }

                Reveal {
                    shown: window.promptList.length > 0
                    gap: window.typing ? 8 : 0
                    Cards {
                        entries: window.heldPromptList
                        onPicked: entry => { window.interacted(); prompt.intent({ On: { card: entry.card.key, then: "Activate" } }); }
                    }
                }

                Reveal {
                    shown: window.barList.length > 0
                    gap: 8
                    Cards {
                        entries: window.heldBarList
                        onPicked: entry => { window.interacted(); (entry.from === "pinned" ? pinned : entry.from === "standing" ? standing : prompt).intent({ On: { card: entry.card.key, then: "Activate" } }); }
                    }
                }

                Reveal {
                    shown: window.toastList.length > 0
                    gap: 0
                    Cards {
                        entries: window.heldToastList
                        highlighted: false
                        onPicked: entry => ambient.intent({ On: { card: entry.card.key, then: "Activate" } })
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
            // The bar lets go by itself. So does anything open whose session is
            // not up (the daemon restarted, or has not answered): with no frame
            // there is nothing for a key to act on, and it must not stay.
            interval: window.expanded ? 20000 : 6000
            running: !interaction.running && (window.barring || (window.typing && !prompt.ready))
            repeat: false
            onTriggered: window.close()
        }

        // The keyboard, whenever the shell has it.
        FocusScope {
            anchors.fill: parent
            focus: window.typing
            Keys.onPressed: event => {
                const keys = Logic.keysOf(event.key, event.text, event.modifiers);
                if (keys.length === 0) return;
                window.interacted();
                event.accepted = true;
                for (const key of keys) handle(key);
            }

            function handle(key) {
                // Escape never depends on the daemon: with no session to ask,
                // it closes here, so the shell can always be got out of.
                if (key.code.Named === "Escape" && window.typing && !prompt.ready) { window.close(); return; }
                if (window.interceptBack(key)) return;
                if (window.prompting) prompt.press(key);
                else chord(key);
            }

            // In the bar a key is a chord, a move in what is current, or the
            // start of typing. Any other key does nothing: the session behind
            // the bar is not on screen, so no key goes to it unnamed.
            function chord(key) {
                const code = key.code;
                if (code.Named === "Escape") {
                    // The list closes back to the bar before the bar closes.
                    if (window.expanded) { window.expanded = false; window.followBar(); } else window.close();
                } else if (code.Named === "Tab" || code.Named === "Right") {
                    window.commitGlance(null);
                } else if (code.Named === "Enter") {
                    window.activateGlance();
                } else if (code.Named === "Down") {
                    window.moveBar(1);
                } else if (code.Named === "Up") {
                    window.moveBar(-1);
                } else if (code.Char !== undefined) {
                    const mode = window.presets.find(p => p.key === code.Char);
                    if (mode && !key.modifiers.control) {
                        window.openPreset(mode);
                    } else {
                        // Not a chord: the first letter of what is being typed.
                        window.openPrompt("", "");
                        prompt.press(key);
                    }
                }
            }
        }
    }
}
