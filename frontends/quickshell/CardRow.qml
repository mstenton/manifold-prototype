import QtQuick
import QtQuick.Effects

// One card, drawn from what it declares: a glyph, the primary line and the
// supporting lines, and its markers. Never from what its values are (§10.5), so
// nothing that arrives late can move it. All text is plain: a card's words are
// data, and a notification's are written by whoever sent it (§10.4).
Item {
    id: root
    property var card: null
    property string heading: ""
    signal picked()
    // Where this row's body is, said whenever the Cursor is on it, so the one
    // highlight can slide there.
    signal cursorAt(real y, real h)
    function announce() { if (card && card.cursor) cursorAt(y + body.y, body.height); }
    onYChanged: announce()
    onCardChanged: announce()
    Component.onCompleted: announce()

    readonly property var spec: card ? card.spec : null
    readonly property var supporting: spec && spec.supporting ? spec.supporting : []
    readonly property bool tall: supporting.length > 0
    // A picture the card declares: where it is, and how much of the card it is.
    readonly property var visual: spec && spec.visual ? spec.visual : null
    readonly property bool large: visual !== null && visual.prominence !== "Accessory"
    readonly property int bodyHeight: large ? 72 : (tall || visual !== null ? Theme.tallRowHeight : Theme.rowHeight)
    readonly property int leading: visual === null ? 44 : (large ? 118 : 62)
    implicitHeight: (heading !== "" ? 22 : 0) + bodyHeight

    // The JSON for a path is its bytes; they are UTF-8.
    function pathOf(bytes) {
        let out = "";
        for (let i = 0; i < bytes.length; ) {
            const b = bytes[i];
            let c, n;
            if (b < 0x80) { c = b; n = 1; }
            else if (b < 0xe0) { c = b & 0x1f; n = 2; }
            else if (b < 0xf0) { c = b & 0x0f; n = 3; }
            else { c = b & 0x07; n = 4; }
            for (let k = 1; k < n; k++) c = c << 6 | (bytes[i + k] & 0x3f);
            out += String.fromCodePoint(c);
            i += n;
        }
        return out;
    }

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
        height: root.bodyHeight
        radius: Theme.radius - 2
        color: hover.hovered ? Theme.raised : "transparent"
        Behavior on color { ColorAnimation { duration: 120 } }

        Item {
            id: picture
            visible: root.visual !== null
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            width: root.large ? 96 : 40
            height: root.large ? 54 : 40
            Image {
                id: art
                anchors.fill: parent
                visible: false
                asynchronous: true
                cache: true
                fillMode: Image.PreserveAspectCrop
                // Decoded no larger than it is shown, whatever the file is.
                sourceSize.width: width * 2
                sourceSize.height: height * 2
                source: root.visual ? "file://" + root.pathOf(root.visual.image) : ""
            }
            Rectangle { id: round; anchors.fill: parent; radius: 8; visible: false; layer.enabled: true }
            MultiEffect {
                anchors.fill: parent
                source: art
                maskEnabled: true
                maskSource: round
                opacity: art.status === Image.Ready ? 1 : 0
            }
        }
        Text {
            id: glyph
            visible: root.visual === null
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
            x: root.leading
            width: parent.width - root.leading - markers.width - 16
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
                visible: root.supporting.length > 0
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
