import QtQuick

// One card, drawn from what it declares: a glyph, the primary line and the
// supporting lines, and its markers. Never from what its values are (§10.5), so
// nothing that arrives late can move it. All text is plain: a card's words are
// data, and a notification's are written by whoever sent it (§10.4).
Item {
    id: root
    property var card: null
    property string heading: ""
    // Whether the Cursor is drawn: only where there is a Cursor to move.
    property bool highlighted: true
    signal picked()

    readonly property var spec: card ? card.spec : null
    readonly property var supporting: spec && spec.supporting ? spec.supporting : []
    readonly property bool tall: supporting.length > 0
    implicitHeight: (heading !== "" ? 22 : 0) + (tall ? Theme.tallRowHeight : Theme.rowHeight)

    Text {
        visible: root.heading !== ""
        text: root.heading.toUpperCase()
        textFormat: Text.PlainText
        color: Theme.muted
        font.family: Theme.family
        font.pixelSize: 10
        font.letterSpacing: 1.5
        x: 4
    }

    Rectangle {
        id: body
        y: root.heading !== "" ? 22 : 0
        width: parent.width
        height: root.tall ? Theme.tallRowHeight : Theme.rowHeight
        radius: Theme.radius - 2
        color: root.highlighted && root.card && root.card.cursor ? Theme.cursor : (hover.hovered ? Theme.raised : "transparent")

        Text {
            id: glyph
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            text: root.spec ? root.spec.glyph : ""
            textFormat: Text.PlainText
            color: Theme.accent
            font.family: Theme.family
            font.pixelSize: 20
        }
        Column {
            anchors.verticalCenter: parent.verticalCenter
            x: 44
            width: parent.width - 44 - markers.width - 16
            Text {
                width: parent.width
                text: root.spec ? root.spec.primary : ""
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.text
                font.family: Theme.family
                font.pixelSize: Theme.textSize
            }
            Text {
                visible: root.tall
                width: parent.width
                text: root.supporting.join("  ·  ")
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
            }
        }
        Text {
            id: markers
            anchors.right: parent.right
            anchors.rightMargin: 12
            anchors.verticalCenter: parent.verticalCenter
            text: root.spec && root.spec.markers ? root.spec.markers.join(" ") : ""
            textFormat: Text.PlainText
            color: Theme.muted
            font.family: Theme.family
            font.pixelSize: Theme.smallSize
        }
        HoverHandler { id: hover }
        TapHandler { onTapped: root.picked() }
    }
}
