import QtQuick

// What the keys do here, as Core declares them (§9.5), after the list: the
// label, then the key. One that cannot be used is faint.
Item {
    id: root
    property var hints: []
    implicitHeight: hints.length > 0 ? 26 : 0
    function keyName(key) {
        const code = key.code;
        let name = code.Named !== undefined ? ({ Enter: "↵", Escape: "esc", Tab: "tab", Up: "↑", Down: "↓", Left: "←", Right: "→", Backspace: "⌫" })[code.Named] : (code.Char === " " ? "space" : code.Char);
        return (key.modifiers && key.modifiers.control ? "ctrl+" : "") + name;
    }
    Row {
        anchors.verticalCenter: parent.verticalCenter
        x: 6
        spacing: 16
        Repeater {
            model: root.hints
            delegate: Text {
                required property var modelData
                text: modelData.glyph + " " + modelData.label + "  " + root.keyName(modelData.key)
                textFormat: Text.PlainText
                color: Theme.muted
                opacity: modelData.unavailable ? 0.4 : 1
                font.family: Theme.family
                font.pixelSize: 10
            }
        }
    }
}
