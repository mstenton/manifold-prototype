.pragma library

// What the shell decides for itself, apart from drawing: kept here so that it
// can be tested without a compositor (tests/tst_logic.qml).

// The words for the closed set of reasons (§11.5), as Core's own text has them.
const reasons = {
    NotInstalled: "not installed",
    NotRunning: "not running",
    Disabled: "disabled",
    TimedOut: "timed out",
    Failed: "failed",
    NotApplicable: "not applicable"
};
function why(reason) {
    return reasons[reason] || "";
}

// Where the bar's line is, following the item and not the row. `pick` names what
// the keys were on; `cursor` is the row it was at, which the nearest surviving
// row takes over when that item has gone.
function follow(entries, pick, cursor) {
    if (entries.length === 0) return { index: 0, pick: null };
    let index = pick === null ? -1 : entries.findIndex(entry => same(entry, pick));
    if (index < 0) index = Math.max(0, Math.min(cursor, entries.length - 1));
    return { index: index, pick: pickOf(entries[index]) };
}
function pickOf(entry) {
    return { from: entry.from, key: JSON.stringify(entry.card.key) };
}
function same(entry, pick) {
    return entry.from === pick.from && JSON.stringify(entry.card.key) === pick.key;
}

// What a key event says, in the neutral vocabulary (crates/vocab/src/key.rs):
// none for a key that says nothing, several for composed or pasted text.
// Meta and Alt chords are not in that vocabulary, so they are not read as the
// plain key they sit on.
function keysOf(key, text, modifiers) {
    if (modifiers & (Qt.MetaModifier | Qt.AltModifier)) return [];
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
    const control = (modifiers & Qt.ControlModifier) !== 0;
    const one = code => ({ code: code, modifiers: { control: control } });
    if (named[key] !== undefined) return [one({ Named: named[key] })];
    // A chord reads the key itself; the text of Ctrl+A is a control byte.
    if (control && key >= Qt.Key_A && key <= Qt.Key_Z) return [one({ Char: String.fromCharCode(key).toLowerCase() })];
    if (control && key === Qt.Key_Space) return [one({ Char: " " })];
    const out = [];
    // By code point, so a character outside the first plane is not cut in two.
    for (const ch of text) {
        const c = ch.codePointAt(0);
        if (c >= 32 && c !== 127) out.push(one({ Char: ch }));
    }
    return out;
}

// The wire counts in bytes of UTF-8 (`text_cursor`); a string here counts in
// UTF-16 units. How many of those the first `bytes` of `text` are.
function unitsAt(text, bytes) {
    let used = 0, units = 0;
    for (const ch of text) {
        if (used >= bytes) break;
        const c = ch.codePointAt(0);
        used += c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
        units += ch.length;
    }
    return units;
}
