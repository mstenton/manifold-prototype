import QtQuick

// What is waiting, as one quiet line under the time: its glyph, what it says,
// how old it is, and how many more there are. It is the Cursor's card, so Tab
// commits it as it would in the list (Core's Complete) and its actions open
// beneath. Plain text; a card's words are data (§10.4).
Item {
    id: root
    property var card: null
    property int others: 0
    // Not the line the Cursor is on, when there are several: quieter, so which
    // line Tab takes is clear without a background behind it.
    property bool dim: false
    opacity: dim ? 0.55 : 1
    Behavior on opacity { NumberAnimation { duration: Theme.animate } }
    signal picked()
    implicitHeight: 28

    readonly property var spec: card ? card.spec : null
    readonly property string primary: spec ? spec.primary : ""
    readonly property string detail: spec && spec.supporting && spec.supporting.length > 0 ? spec.supporting[0] : ""
    readonly property string age: spec && spec.markers && spec.markers.length > 0 ? spec.markers[0] : ""

    Text {
        id: glyph
        x: 6
        anchors.verticalCenter: parent.verticalCenter
        text: root.spec ? root.spec.glyph : ""
        textFormat: Text.PlainText
        renderType: Text.NativeRendering
        color: Theme.kindGlyph(root.spec ? root.spec.glyph : "")
        font.family: Theme.family
        font.pixelSize: 15
    }
    Text {
        id: trailing
        anchors.right: parent.right
        anchors.rightMargin: 6
        anchors.verticalCenter: parent.verticalCenter
        text: (root.age + (root.others > 0 ? "  +" + root.others : "")).trim()
        textFormat: Text.PlainText
        renderType: Text.NativeRendering
        color: Theme.muted
        font.family: Theme.family
        font.pixelSize: Theme.smallSize
    }
    Text {
        x: 30
        width: parent.width - 30 - trailing.width - 14
        anchors.verticalCenter: parent.verticalCenter
        text: root.primary
        textFormat: Text.PlainText
        renderType: Text.NativeRendering
        elide: Text.ElideRight
        maximumLineCount: 1
        color: Theme.text
        font.family: Theme.family
        font.pixelSize: Theme.textSize - 1
    }
    TapHandler { onTapped: root.picked() }
}
