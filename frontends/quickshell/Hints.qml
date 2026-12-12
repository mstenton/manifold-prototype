import QtQuick

// What the bar waits for: one chip for each chord. Drawn from Chords.qml, so the
// bar says what its keys do.
Flow {
    spacing: 6
    Repeater {
        model: Chords.order
        delegate: Rectangle {
            required property string modelData
            height: 28
            width: label.implicitWidth + 20
            radius: 14
            color: Theme.raised
            Text {
                id: label
                anchors.centerIn: parent
                text: Chords.hint(modelData) + "  " + Chords.modes[modelData].label
                textFormat: Text.PlainText
                color: Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
            }
        }
    }
}
