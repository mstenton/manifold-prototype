import QtQuick
import QtQuick.Effects
import Quickshell.Wayland
import Quickshell.Hyprland

// The context panel (§9.4): what Core says about the subject the Cursor is on.
// Sized from what is declared and never from its values (§10.5), so a value
// that arrives late cannot move anything. A panel that is only a heading is a
// quiet line, not a box, so it cannot be taken for a card.
Item {
    id: root
    property var panel: null

    readonly property var spec: panel ? panel.spec : null
    readonly property var fields: spec ? spec.fields : []
    readonly property var visual: spec && spec.visual ? spec.visual : null
    readonly property bool wellShown: visual !== null && visual.prominence !== "Accessory"
    readonly property bool headingOnly: fields.length === 0 && !wellShown
    // A panel is a glance: at most this many rows, then a second column.
    readonly property int mostRows: 8
    readonly property int shownFields: Math.min(fields.length, 2 * mostRows)
    readonly property int columns: shownFields > mostRows ? 2 : 1
    readonly property int rows: columns === 2 ? Math.ceil(shownFields / 2) : shownFields
    readonly property int line: 22
    readonly property int pad: 8
    readonly property int wellSide: 110
    // A window to show is wide, as a window is.
    readonly property string windowName: visual && visual.window ? visual.window : ""
    // Several windows laid out as their workspace has them.
    readonly property var arrangement: visual && visual.arrangement ? visual.arrangement : null
    readonly property var tiles: arrangement ? arrangement.tiles : []
    readonly property int wellWidth: windowName !== "" || arrangement !== null ? 196 : wellSide
    // The compositor's toplevel for that window, found by its address. Looked
    // for only while a panel is up that names one.
    readonly property var windowTop: windowName !== "" && visible ? toplevel(windowName) : null
    function toplevel(name) {
        const want = name.replace(/^0x/, "").toLowerCase();
        const list = Hyprland.toplevels.values;
        for (let i = 0; i < list.length; i++)
            if (String(list[i].address).replace(/^0x/, "").toLowerCase() === want) return list[i].wayland;
        return null;
    }
    readonly property int boxHeight: Math.max((1 + rows) * line, wellShown ? wellSide : 0) + 2 * pad

    visible: panel !== null
    implicitHeight: panel === null ? 0 : (headingOnly ? 26 : boxHeight)

    // Keep the declared geometry while the first live answer is outstanding.
    // A resolved heading can legitimately equal its fallback.
    readonly property bool pending: !!(panel && panel.heading_pending)


    Item {
        id: content
        anchors.fill: parent
        opacity: root.panel && !root.pending ? 1 : 0
        Behavior on opacity {
            id: fade
            enabled: fade.targetValue === 1
            NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic }
        }

        // Heading only: said quietly.
        Text {
            renderType: Text.NativeRendering
            font.hintingPreference: Font.PreferFullHinting
            visible: root.headingOnly
            x: 4
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - 8
            text: root.spec ? (root.visual ? root.visual.glyph + " " : "") + root.spec.heading.value : ""
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.muted
            font.family: Theme.family
            font.pixelSize: Theme.smallSize
        }

        // A glow of the picture's colour, when the panel has one: behind the box
        // and a little beyond it, and through it from the picture's side. It is
        // read from whatever picture the panel declares, so it is the same for a
        // track's art, a game's cover, an image or any later panel that has one.
        Tint { id: tint; path: art.status === Image.Ready ? well.file : "" }
        property color glowColor: tint.rgb ? Theme.rgba(Theme.calmed(tint.rgb), 255) : "transparent"
        Behavior on glowColor { ColorAnimation { duration: Theme.still ? 0 : 450 } }
        property real glowStrength: tint.rgb && !root.headingOnly ? 1 : 0
        Behavior on glowStrength { NumberAnimation { duration: Theme.still ? 0 : 450 } }

        Rectangle {
            id: halo
            visible: false
            anchors.fill: box
            anchors.margins: 4
            radius: box.radius
            color: content.glowColor
        }
        MultiEffect {
            anchors.fill: halo
            source: halo
            autoPaddingEnabled: true
            blurEnabled: true
            blurMax: 48
            blur: 1.0
            opacity: 0.12 * content.glowStrength
        }

        Rectangle {
            id: box
            visible: !root.headingOnly
            anchors.fill: parent
            radius: Theme.radius - 2
            color: Theme.raised

            // The colour reaches in from the picture's side.
            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                opacity: content.glowStrength
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0; color: Qt.rgba(content.glowColor.r, content.glowColor.g, content.glowColor.b, 0.2) }
                    GradientStop { position: 0.7; color: Qt.rgba(content.glowColor.r, content.glowColor.g, content.glowColor.b, 0) }
                    GradientStop { position: 1; color: Qt.rgba(content.glowColor.r, content.glowColor.g, content.glowColor.b, 0) }
                }
            }

            // The picture, or the subject's glyph standing in for it.
            Item {
                id: well
                visible: root.wellShown
                x: root.pad
                y: root.pad
                width: root.wellWidth
                height: root.wellSide
                readonly property string file: root.visual && root.visual.image ? root.visual.image.value : ""
                // The heading and artwork can arrive in separate frames.
                // Give a bound image a moment before showing its fallback.
                Timer {
                    id: awaitArt
                    interval: 160
                }
                readonly property bool waitingForFile: visible && !root.pending
                    && !!root.visual?.image?.binding && file === ""
                onWaitingForFileChanged: {
                    if (waitingForFile) awaitArt.restart()
                    else awaitArt.stop()
                }
                Rectangle { anchors.fill: parent; radius: 8; color: Theme.raised }
                Image {
                    id: art
                    anchors.fill: parent
                    visible: false
                    asynchronous: true
                    cache: true
                    fillMode: Image.PreserveAspectCrop
                    sourceSize.width: root.wellSide * 2
                    sourceSize.height: root.wellSide * 2
                    source: well.file !== "" ? "file://" + well.file : ""
                }
                Rectangle { id: round; anchors.fill: parent; radius: 8; visible: false; layer.enabled: true }
                MultiEffect {
                    anchors.fill: parent
                    source: art
                    maskEnabled: true
                    maskSource: round
                    opacity: art.status === Image.Ready && !(live.item && live.item.hasContent) ? 1 : 0
                    Behavior on opacity { NumberAnimation { duration: Theme.animate } }
                }
                // The window itself, live, while this panel is up and no longer:
                // the capture ends when the loader does.
                Loader {
                    id: live
                    anchors.fill: parent
                    active: root.windowTop !== null
                    layer.enabled: true
                    layer.effect: MultiEffect { maskEnabled: true; maskSource: round }
                    sourceComponent: ScreencopyView {
                        captureSource: root.windowTop
                        live: true
                        paintCursor: false
                    }
                }
                // The workspace's windows in their places, scaled to fit, live
                // while this panel is up. A window that cannot be captured
                // keeps its outline.
                Item {
                    id: desk
                    readonly property real ratio: root.arrangement
                        ? Math.min(well.width / root.arrangement.width, well.height / root.arrangement.height) : 0
                    width: root.arrangement ? root.arrangement.width * ratio : 0
                    height: root.arrangement ? root.arrangement.height * ratio : 0
                    anchors.centerIn: parent
                    clip: true
                    Repeater {
                        model: root.visible ? root.tiles : []
                        delegate: Rectangle {
                            id: tile
                            required property var modelData
                            required property int index
                            readonly property var surface: root.toplevel(modelData.window)
                            x: modelData.x * desk.ratio
                            y: modelData.y * desk.ratio
                            width: modelData.width * desk.ratio
                            height: modelData.height * desk.ratio
                            // Most recently focused first, so it goes on top.
                            z: root.tiles.length - index
                            color: Theme.raised
                            border.width: 1
                            border.color: Theme.muted
                            Loader {
                                anchors.fill: parent
                                anchors.margins: 1
                                active: tile.surface !== null
                                sourceComponent: ScreencopyView {
                                    captureSource: tile.surface
                                    live: true
                                    paintCursor: false
                                }
                            }
                        }
                    }
                }
                Text {
                    renderType: Text.NativeRendering
                    font.hintingPreference: Font.PreferFullHinting
                    anchors.centerIn: parent
                    visible: root.tiles.length === 0 && !awaitArt.running
                        && (art.status === Image.Null || art.status === Image.Error)
                        && !(live.item && live.item.hasContent)
                    text: root.visual ? root.visual.glyph : ""
                    textFormat: Text.PlainText
                    color: root.visual && root.visual.prominence === "Dominant" ? Theme.text : Theme.muted
                    font.family: Theme.family
                    font.pixelSize: root.visual && root.visual.prominence === "Dominant" ? 48 : 22
                }
            }

            Item {
                id: body
                x: root.pad + (root.wellShown ? root.wellWidth + root.pad : 0)
                y: root.pad
                width: parent.width - x - root.pad
                height: parent.height - 2 * root.pad

                Text {

                    renderType: Text.NativeRendering

                    font.hintingPreference: Font.PreferFullHinting
                    width: parent.width
                    height: root.line
                    verticalAlignment: Text.AlignVCenter
                    text: root.spec ? (!root.wellShown && root.visual ? root.visual.glyph + " " : "") + root.spec.heading.value : ""
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: Theme.text
                    font.family: Theme.family
                    font.pixelSize: Theme.textSize
                }

                Repeater {
                    model: root.fields.slice(0, root.shownFields)
                    delegate: Item {
                        id: cell
                        required property var modelData
                        required property int index
                        readonly property real cellWidth: body.width / root.columns
                        readonly property int labelWidth: modelData.label === "" ? 0 : (root.columns === 2 ? 64 : 92)
                        x: Math.floor(index / root.rows) * cellWidth
                        y: (index % root.rows + 1) * root.line
                        width: cellWidth - (root.columns === 2 ? 8 : 0)
                        height: root.line

                        Text {

                            renderType: Text.NativeRendering

                            font.hintingPreference: Font.PreferFullHinting
                            visible: cell.labelWidth > 0
                            width: cell.labelWidth
                            height: parent.height
                            verticalAlignment: Text.AlignVCenter
                            text: cell.modelData.label
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            color: Theme.muted
                            font.family: Theme.family
                            font.pixelSize: Theme.smallSize
                        }
                        Text {
                            renderType: Text.NativeRendering
                            font.hintingPreference: Font.PreferFullHinting
                            visible: !cell.modelData.progress
                            x: cell.labelWidth
                            width: parent.width - x
                            height: parent.height
                            verticalAlignment: Text.AlignVCenter
                            text: cell.modelData.value.value
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            color: Theme.text
                            font.family: Theme.family
                            font.pixelSize: Theme.smallSize + 1
                        }
                        // How far along, for a Frontend that can draw it; the
                        // value stays beside it as text (§10.4).
                        Item {
                            visible: !!cell.modelData.progress
                            x: cell.labelWidth
                            width: parent.width - x
                            height: parent.height
                            readonly property real fraction: cell.modelData.progress ? Math.max(0, Math.min(1, parseFloat(cell.modelData.progress.value) || 0)) : 0
                            Rectangle {
                                id: track
                                anchors.verticalCenter: parent.verticalCenter
                                width: parent.width - label.implicitWidth - 8
                                height: 5
                                radius: 2.5
                                color: Theme.cursor
                                Rectangle {
                                    width: track.width * parent.parent.fraction
                                    height: parent.height
                                    radius: parent.radius
                                    color: Theme.accent
                                    Behavior on width { NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
                                }
                            }
                            Text {
                                renderType: Text.NativeRendering
                                font.hintingPreference: Font.PreferFullHinting
                                id: label
                                anchors.right: parent.right
                                height: parent.height
                                verticalAlignment: Text.AlignVCenter
                                text: cell.modelData.value.value
                                textFormat: Text.PlainText
                                color: Theme.muted
                                font.family: Theme.family
                                font.pixelSize: Theme.smallSize
                            }
                        }
                    }
                }
            }
        }
    }
}
