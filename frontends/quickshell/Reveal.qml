import QtQuick

// A section of the pill that opens and closes by its height, with a fade, so
// that what is above and below it moves smoothly instead of snapping when it
// comes or goes. It holds its content (and so its size) while it closes, which
// is why whatever feeds it must not be emptied before it has finished. The gap
// above it grows with it, so no gap is left behind.
Item {
    id: root
    property bool shown: false
    property int gap: 8
    // Set by whoever holds the pill: whether it is already up.
    property bool settled: parent && parent.settled === true
    default property alias content: holder.data
    property real amount: shown ? 1 : 0
    // Opening from nothing the pill's own growth is the whole movement; its
    // sections are simply there. Only once it is up do they open and close by
    // their own height, or each would wait for the pill and then move again.
    Behavior on amount {
        id: reveal
        enabled: root.settled
        NumberAnimation { duration: reveal.targetValue ? Theme.grow : Theme.dismiss; easing.type: Easing.OutCubic }
    }

    visible: amount > 0.001
    clip: true
    opacity: amount
    width: parent ? parent.width : 0
    height: Math.round((holder.childrenRect.height + gap) * amount)

    Item {
        id: holder
        y: Math.round(root.gap * root.amount)
        width: parent.width
        height: childrenRect.height
    }
}
