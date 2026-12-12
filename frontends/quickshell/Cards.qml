import QtQuick

// A list of cards with the one highlight that slides to the Cursor's row, so
// moving is seen. The highlight is part of the list, so it moves with it and an
// open list never leaves one behind in another. `entries` are the rows to show:
// each has a `card` (with its own `cursor`), and a `heading` and `note` that may
// be empty.
Item {
    id: root
    property var entries: []
    // Whether the highlight is drawn: a toast is shown without one.
    property bool highlighted: true
    signal picked(var entry)

    property real cursorY: 0
    property real cursorH: 0
    readonly property bool cursorRow: entries.some(entry => entry.card && entry.card.cursor)

    width: parent ? parent.width : 0
    height: column.implicitHeight

    Rectangle {
        id: highlight
        width: parent.width
        y: root.cursorY
        height: root.cursorH
        radius: Theme.radius - 2
        color: Theme.cursor
        opacity: root.highlighted && root.cursorRow && root.cursorH > 0 ? 1 : 0
        // It slides between rows, and is simply there when the list opens.
        Behavior on y { enabled: highlight.opacity === 1; NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
        Behavior on height { NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
        // It fades in with its row, and goes the moment the row does, or it
        // would hang in the air where the list was.
        Behavior on opacity { enabled: root.cursorRow; NumberAnimation { duration: Theme.animate } }
    }

    Column {
        id: column
        width: parent.width
        spacing: 8
        Repeater {
            model: root.entries
            delegate: CardRow {
                required property var modelData
                width: column.width
                card: modelData.card
                note: modelData.note
                heading: modelData.heading
                enabled: modelData.card !== null
                onCursorAt: (y, h) => { root.cursorY = y; root.cursorH = h; }
                onPicked: root.picked(modelData)
            }
        }
    }
}
