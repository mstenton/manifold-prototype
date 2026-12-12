pragma Singleton
import QtQuick

// One place for the look, so the shell's single surface and everything in it
// agree. These are the Wayland Frontend's own colours (theme.rs), restated.
QtObject {
    readonly property color background: Qt.rgba(16 / 255, 16 / 255, 18 / 255, 0.55)
    readonly property color raised: Qt.rgba(1, 1, 1, 0.07)
    readonly property color cursor: Qt.rgba(1, 1, 1, 0.12)
    readonly property color text: "#e6e6e6"
    readonly property color muted: "#8a8d93"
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
    readonly property int width: 560
    readonly property string timeFormat: "HH:mm"
    readonly property int mostCards: 6
    readonly property int animate: 160
    // The bar growing into a prompt is the largest movement there is.
    readonly property int grow: 260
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
}
