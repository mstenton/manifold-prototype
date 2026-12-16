pragma Singleton
import QtQuick
import Quickshell

// One place for the look, so the shell's single surface and everything in it
// agree. These are the Wayland Frontend's own colours (theme.rs), restated.
QtObject {
    readonly property color background: Qt.rgba(16 / 255, 16 / 255, 18 / 255, 0.74)
    readonly property color raised: Qt.rgba(1, 1, 1, 0.07)
    readonly property color cursor: Qt.rgba(1, 1, 1, 0.12)
    readonly property color text: "#e6e6e6"
    readonly property color muted: "#b6bac1"
    readonly property color accent: "#5c789c"
    readonly property color urgent: "#ec7266"
    readonly property string family: "JetBrainsMono Nerd Font"
    readonly property int textSize: 14
    readonly property int smallSize: 12
    readonly property int radius: 14
    readonly property int pillRadius: 22
    readonly property int padding: 12
    readonly property int rowHeight: 40
    readonly property int tallRowHeight: 56
    readonly property int entryHeight: 44
    readonly property int width: 600
    readonly property string timeFormat: "HH:mm"
    readonly property int mostCards: 6
    // Set MANIFOLD_REDUCED_MOTION where the shell is started and nothing moves
    // or pulses: every change is simply there. When things are drawn is the
    // same either way.
    readonly property bool still: !!Quickshell.env("MANIFOLD_REDUCED_MOTION")
    readonly property int animate: still ? 0 : 130
    // The bar growing into a prompt is the largest movement there is.
    readonly property int grow: still ? 0 : 180
    readonly property int dismiss: still ? 0 : 90
    function status(level) {
        switch (level) {
        case "Good": return "#8cc890";
        case "Active": return "#80b4e8";
        case "Warning": return "#e8c064";
        case "Critical": return "#ec7266";
        default: return muted;
        }
    }
    readonly property color matchText: "#e8ce76"

    // ---- Colour. A Provider declares a glyph and a kind of token and never a
    // colour; the theme gives each its hue (§10), so a glyph has the same hue
    // wherever it appears and a colour keeps one meaning.

    function rgba(c, alpha) { return Qt.rgba(c[0] / 255, c[1] / 255, c[2] / 255, alpha / 255); }
    function mix(a, b, amount) {
        // `a` moved toward `b`, `amount` of 255 of the way.
        const k = amount / 255;
        return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
    }

    // Few, muted hues, apart from the chip hues and the match yellow, and none
    // a red or orange: those are statuses, and a kind must not read as a warning.
    readonly property var kindHues: [[92, 132, 214], [92, 168, 112], [84, 170, 200], [176, 150, 110]]
    function kindOf(glyph) {
        const g = (glyph || "").trim();
        if (g === "") return null;
        let hash = 0x811c9dc5;
        for (const ch of g) hash = Math.imul(hash ^ ch.codePointAt(0), 0x01000193) >>> 0;
        return kindHues[hash % kindHues.length];
    }
    function kindGlyph(glyph) {
        const hue = kindOf(glyph);
        if (hue === null) return text;
        const m = mix([238, 238, 238], hue, 215);
        return Qt.rgba(m[0] / 255, m[1] / 255, m[2] / 255, 1);
    }
    // How a picture's colour is pulled toward the grey of its own lightness: a
    // vivid icon would outshout the plain rows around it.
    function calmed(c) {
        const grey = (c[0] * 3 + c[1] * 6 + c[2]) / 10;
        return mix(c, [grey, grey, grey], 90);
    }
    // Colours of pictures already read, by path, so a row rebuilt a frame later
    // has its colour at once and nothing changes when it comes.
    property var tints: ({})

    // A picture's colour made into a glow: calmed a little, and never so dark
    // that it does not show against the pill.
    function glow(c) {
        const k = calmed(c);
        const top = Math.max(k[0], k[1], k[2], 1);
        const lift = top < 150 ? 150 / top : 1;
        return Qt.rgba(Math.min(255, k[0] * lift) / 255, Math.min(255, k[1] * lift) / 255, Math.min(255, k[2] * lift) / 255, 1);
    }

    // The chips: a body lit from above, the glyph in the kind's brighter colour,
    // and the label beside it.
    function chip(kind, pinned) {
        let body, glyph, label;
        if (pinned) return { top: Qt.rgba(1, 1, 1, 22 / 255), bottom: Qt.rgba(1, 1, 1, 12 / 255), glyph: "#b0b0b0", text: "#949494" };
        switch (kind) {
        case "Container": body = [54, 150, 170]; glyph = "#7ac8d6"; label = "#bac8ce"; break;
        case "Modifier": body = [148, 92, 196]; glyph = "#be9ae2"; label = "#cac0d6"; break;
        case "Scope": body = [202, 94, 136]; glyph = "#e896ac"; label = "#d6c0c6"; break;
        case "Item": body = [88, 168, 98]; glyph = "#96d29e"; label = "#c0d2c2"; break;
        default: body = [204, 124, 40]; glyph = "#e2aa62"; label = "#d6c8b8"; break;
        }
        const shift = (c, by) => Math.max(0, Math.min(255, c + by));
        const tone = (by, alpha) => Qt.rgba(shift(body[0], by) / 255, shift(body[1], by) / 255, shift(body[2], by) / 255, (96 + alpha) / 255);
        return { top: tone(12, 14), bottom: tone(-8, -10), glyph: glyph, text: label };
    }
}
