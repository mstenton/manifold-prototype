import QtQuick
import "logic.js" as Logic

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
                id: token
                required property var modelData
                required property int index
                readonly property var look: Theme.chip(modelData.kind, index < (root.frame ? root.frame.pinned : 0))
                height: 26
                width: row.implicitWidth + 20
                radius: 13
                anchors.verticalCenter: parent.verticalCenter
                gradient: Gradient {
                    GradientStop { position: 0; color: token.look.top }
                    GradientStop { position: 1; color: token.look.bottom }
                }
                Row {
                    id: row
                    anchors.centerIn: parent
                    spacing: 5
                    Text {
                        text: token.modelData.glyph
                        textFormat: Text.PlainText
                        renderType: Text.NativeRendering
                        color: token.look.glyph
                        font.family: Theme.family
                        font.pixelSize: Theme.smallSize
                    }
                    // The label of the newest chip only; the rest are their glyph.
                    Text {
                        visible: token.index === root.tokens.length - 1
                        text: token.modelData.label
                        textFormat: Text.PlainText
                        renderType: Text.NativeRendering
                        color: token.look.text
                        font.family: Theme.family
                        font.pixelSize: Theme.smallSize
                    }
                }
            }
        }

        Item {
            height: Theme.entryHeight
            width: Math.max(40, typed.x + typed.implicitWidth + 4)
            // What is being waited for, when something is.
            Text {
                id: typed
                // Typed text, caret, placeholder and ghost are laid out from the
                // same font with the same rendering, so their advances agree.
                renderType: Text.NativeRendering
                font.hintingPreference: Font.PreferFullHinting
                anchors.verticalCenter: parent.verticalCenter
                // A placeholder starts after the caret, not under it.
                x: root.tail.length > 0 ? 0 : 6
                text: root.tail.length > 0 ? root.tail : (root.frame && root.frame.placeholder ? root.frame.placeholder : "")
                textFormat: Text.PlainText
                color: root.tail.length > 0 ? Theme.text : Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.textSize
            }
            Rectangle {
                // The text cursor: after `caret` characters of the tail.
                x: Math.round(caretMetrics.advanceWidth)
                anchors.verticalCenter: parent.verticalCenter
                width: 2
                height: 20
                radius: 1
                color: Theme.text
                // A step, not a fade: a fade redraws the pill (and its masked
                // layer) every vsync, ~185 frames/s; a step redraws twice a second.
                opacity: 1.0
                Timer {
                    interval: 500
                    repeat: true
                    running: root.visible && !Theme.still
                    onTriggered: parent.opacity = parent.opacity > 0.5 ? 0.2 : 1.0
                    onRunningChanged: if (!running) parent.opacity = 1.0
                }
            }
            TextMetrics {
                id: caretMetrics
                font: typed.font
                text: root.tail.slice(0, Logic.unitsAt(root.tail, root.caret))
            }
            Text {
                renderType: Text.NativeRendering
                visible: root.frame && root.frame.ghost && root.tail.length > 0
                x: Math.round(typed.implicitWidth)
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
        // Stepped, not faded: a continuous fade redraws the whole masked pill
        // layer every vsync (~190 frames/s, ~19% GPU). Four steps a second.
        opacity: 1.0
        Timer {
            interval: 700
            repeat: true
            running: parent.visible && !Theme.still
            onTriggered: parent.opacity = parent.opacity > 0.7 ? 0.35 : 1.0
            onRunningChanged: if (!running) parent.opacity = 1.0
        }
    }
}
