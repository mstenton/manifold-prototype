import QtQuick

// The typed prompt: chips for what is committed, the text, and a caret. All of
// it is what the frame says (tokens, tail, text_cursor, ghost, placeholder).
Rectangle {
    id: root
    property var frame: null
    height: Theme.entryHeight
    radius: Theme.radius
    color: Theme.raised

    readonly property var tokens: frame ? frame.tokens : []
    readonly property string tail: frame ? frame.tail : ""
    readonly property int caret: frame ? frame.text_cursor : 0

    Row {
        anchors.verticalCenter: parent.verticalCenter
        x: Theme.padding
        spacing: 8

        Repeater {
            model: root.tokens
            delegate: Rectangle {
                required property var modelData
                required property int index
                height: 26
                width: chip.implicitWidth + 16
                radius: 13
                color: Theme.accent
                anchors.verticalCenter: parent.verticalCenter
                Text {
                    renderType: Text.NativeRendering
                    font.hintingPreference: Font.PreferFullHinting
                    id: chip
                    anchors.centerIn: parent
                    // The label of the newest chip only; the rest are their glyph.
                    text: modelData.glyph + (index === root.tokens.length - 1 ? " " + modelData.label : "")
                    textFormat: Text.PlainText
                    color: Theme.text
                    font.family: Theme.family
                    font.pixelSize: Theme.smallSize
                }
            }
        }

        Item {
            height: Theme.entryHeight
            width: Math.max(40, typed.implicitWidth + 4)
            // What is being waited for, when something is.
            Text {
                id: typed
                anchors.verticalCenter: parent.verticalCenter
                text: root.tail.length > 0 ? root.tail : (root.frame && root.frame.placeholder ? root.frame.placeholder : "")
                textFormat: Text.PlainText
                color: root.tail.length > 0 ? Theme.text : Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.textSize
            }
            Rectangle {
                // The text cursor: after `caret` characters of the tail.
                x: caretMetrics.advanceWidth
                anchors.verticalCenter: parent.verticalCenter
                width: 2
                height: 20
                radius: 1
                color: Theme.text
                SequentialAnimation on opacity {
                    loops: Animation.Infinite
                    NumberAnimation { to: 0.2; duration: 500 }
                    NumberAnimation { to: 1.0; duration: 500 }
                }
            }
            TextMetrics {
                id: caretMetrics
                font: typed.font
                text: root.tail.slice(0, root.caret)
            }
            Text {
                renderType: Text.NativeRendering
                visible: root.frame && root.frame.ghost && root.tail.length > 0
                x: typed.implicitWidth + 2
                anchors.verticalCenter: parent.verticalCenter
                text: root.frame && root.frame.ghost ? root.frame.ghost : ""
                textFormat: Text.PlainText
                color: Theme.muted
                font: typed.font
            }
        }
    }

    Text {

        renderType: Text.NativeRendering

        font.hintingPreference: Font.PreferFullHinting
        visible: root.frame !== null && root.frame.busy !== null && root.frame.busy !== undefined
        anchors.right: parent.right
        anchors.rightMargin: Theme.padding
        anchors.verticalCenter: parent.verticalCenter
        text: root.frame && root.frame.busy ? root.frame.busy : ""
        textFormat: Text.PlainText
        color: Theme.muted
        font.family: Theme.family
        font.pixelSize: Theme.smallSize
        SequentialAnimation on opacity {
            running: parent.visible
            loops: Animation.Infinite
            NumberAnimation { to: 0.35; duration: 700; easing.type: Easing.InOutSine }
            NumberAnimation { to: 1.0; duration: 700; easing.type: Easing.InOutSine }
        }
    }
}
