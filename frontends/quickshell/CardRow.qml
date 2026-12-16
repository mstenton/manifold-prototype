import QtQuick
import QtQuick.Effects
import "logic.js" as Logic

// One card, drawn from what it declares: a glyph or picture or graph, the
// primary line and the supporting lines, its markers and gauges. Never from what
// its values are (§10.5), so nothing that arrives late can move it. Where the
// typed text was found it is picked out; everything else is plain, since a
// card's words are data and a notification's are written by whoever sent it
// (§10.4).
Item {
    id: root
    property var card: null
    property string heading: ""
    // A line that is not a card: why a section has none.
    property string note: ""
    signal picked()
    // For a screen reader: the row is one item, its lines and why it cannot be
    // used.
    Accessible.role: note === "" ? Accessible.ListItem : Accessible.StaticText
    Accessible.name: spec ? [spec.primary].concat(supporting).join(", ") : note
    Accessible.description: unavailable ? Logic.why(card.unavailable) : ""
    Accessible.selected: !!(card && card.cursor)
    Accessible.onPressAction: picked()
    // Where this row's body is, said whenever the Cursor is on it, so the one
    // highlight can slide there.
    signal cursorAt(real y, real h)
    function announce() { if (card && card.cursor) cursorAt(y + body.y, body.height); }
    onYChanged: announce()
    onCardChanged: {
        announce();
        // An Integrator invalidates the listing when a planned asset lands.
        // Retry failed image loads on that new frame, keeping the well fixed.
        if (art && art.status === Image.Error) imageRevision++;
        if (badge && badge.status === Image.Error) badgeRevision++;
    }
    Component.onCompleted: announce()

    readonly property var spec: card ? card.spec : null
    readonly property var supporting: spec && spec.supporting ? spec.supporting : []
    readonly property var gauges: spec && spec.gauges ? spec.gauges : ({})
    readonly property var status: gauges.status ? gauges.status : null
    readonly property var series: gauges.series ? gauges.series : null
    readonly property var meter: gauges.meter ? gauges.meter : null
    readonly property bool tall: supporting.length > 0
    readonly property bool unavailable: card !== null && card.unavailable !== null && card.unavailable !== undefined
    // A picture the card declares, or else a graph that is its subject: where
    // it is, and how much of the card it is.
    readonly property var visual: spec && spec.visual ? spec.visual : null
    readonly property bool graphWell: visual === null && series !== null && series.prominence !== "Accessory"
    readonly property bool hasWell: visual !== null || graphWell
    readonly property string wellSize: visual !== null ? visual.prominence : (graphWell ? series.prominence : "Accessory")
    readonly property bool large: hasWell && wellSize !== "Accessory"
    readonly property bool dominant: hasWell && wellSize === "Dominant"
    // A line each for what the card says, so it is as tall as it has lines.
    readonly property int lines: Math.min(supporting.length, 3)
    readonly property int bodyHeight: note !== "" ? 30 : Math.max(dominant ? 100 : (large ? 72 : 0), hasWell ? Theme.tallRowHeight : 0, lines === 0 ? Theme.rowHeight : 39 + 16 * lines)
    readonly property int leading: hasWell ? (dominant ? 138 : (large ? 118 : 62)) : 44
    readonly property bool sparkTrailing: series !== null && series.prominence === "Accessory"
    readonly property int gaugeWidth: meter !== null ? 56 + (wordedMeter ? meterSlot.width + 8 : 0) : (sparkTrailing ? 64 : 0)
    implicitHeight: (heading !== "" ? 22 : 0) + bodyHeight

    function utf8(text) {
        // Bytes a JavaScript string takes in UTF-8, one code point at a time.
        const lengths = [];
        for (const ch of text) { const c = ch.codePointAt(0); lengths.push(c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4); }
        return lengths;
    }
    function safe(text) { return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;"); }
    // The text with the byte ranges Core says matched picked out. The text is
    // escaped first, so it can only ever be text.
    function marked(text, ranges) {
        if (!ranges || ranges.length === 0) return safe(text);
        const chars = Array.from(text), lengths = utf8(text);
        let out = "", byte = 0, i = 0;
        const inside = at => ranges.some(r => at >= r.start && at < r.end);
        let open = false;
        for (; i < chars.length; i++) {
            const hit = inside(byte);
            if (hit && !open) { out += "<font color=\"" + Theme.matchText + "\">"; open = true; }
            if (!hit && open) { out += "</font>"; open = false; }
            out += safe(chars[i]);
            byte += lengths[i];
        }
        return out + (open ? "</font>" : "");
    }
    function linesRanges(index) {
        const found = spec && spec.supporting_matches ? spec.supporting_matches.filter(m => m[0] === index).map(m => m[1]) : [];
        return found;
    }
    // The words of a meter are a live value that changes width as it moves, so
    // they get a slot of their own, sized for the widest reading, and the
    // other markers keep theirs (§10.5: updates never reflow).
    readonly property bool wordedMeter: meter !== null && spec && spec.markers && meter.text < spec.markers.length
    readonly property string meterWords: wordedMeter ? spec.markers[meter.text] : ""
    readonly property string markerText: {
        const list = spec && spec.markers ? spec.markers.slice() : [];
        if (wordedMeter) list.splice(meter.text, 1);
        if (unavailable) list.push("unavailable: " + Logic.why(card.unavailable));
        return list.join(" ");
    }

    // Colour. A picture tints its row; a row with no picture is tinted by its
    // glyph's kind, more faintly, and one whose picture has not come yet is
    // left plain so its colour does not change when it arrives.
    readonly property string imagePath: visual ? pathOf(visual.image) : ""
    readonly property string badgePath: visual && visual.badge ? pathOf(visual.badge.image) : ""
    property int imageRevision: 0
    property int badgeRevision: 0
    readonly property var pictureTint: tinter.rgb
    readonly property var kindHue: !hasWell ? Theme.kindOf(spec ? spec.glyph : "") : null
    readonly property var washColor: pictureTint !== null ? Theme.calmed(pictureTint) : (visual === null ? kindHue : null)
    readonly property int washAlpha: pictureTint !== null ? 72 : 44

    Tint { id: tinter; path: art.status === Image.Ready ? root.imagePath : "" }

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
    function imageUrl(path, revision) {
        return path === "" ? "" : "file://" + encodeURI(path).replace(/#/g, "%23").replace(/\?/g, "%3F") + "#" + revision;
    }

    Text {

        renderType: Text.NativeRendering

        font.hintingPreference: Font.PreferFullHinting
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
        color: hover.hovered && root.note === "" ? Theme.raised : "transparent"
        Behavior on color { ColorAnimation { duration: Theme.still ? 0 : 120 } }

        // A wash of colour from the left edge: the picture's own colour, calmed,
        // or for a row with only a glyph that glyph's kind, more faintly.
        Rectangle {
            anchors.fill: parent
            radius: body.radius
            visible: root.note === "" && root.washColor !== null
            opacity: root.unavailable ? 0.5 : 1
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop { position: 0; color: root.washColor ? Theme.rgba(root.washColor, root.washAlpha) : "transparent" }
                GradientStop { position: 0.55; color: root.washColor ? Theme.rgba(root.washColor, 0) : "transparent" }
                GradientStop { position: 1; color: root.washColor ? Theme.rgba(root.washColor, 0) : "transparent" }
            }
        }

        // Only the content of an unavailable card is dimmed, not the row.
        Item {
            anchors.fill: parent
            opacity: root.unavailable ? 0.5 : 1
            Behavior on opacity { NumberAnimation { duration: Theme.animate } }

            // In the Selection.
            Rectangle {
                visible: root.card !== null && root.card.selected
                x: 2
                anchors.verticalCenter: parent.verticalCenter
                width: 3
                height: parent.height - 16
                radius: 1.5
                color: Theme.accent
            }

            Text {

                renderType: Text.NativeRendering

                font.hintingPreference: Font.PreferFullHinting
                visible: root.note !== ""
                x: 10
                width: parent.width - 20
                anchors.verticalCenter: parent.verticalCenter
                text: root.note
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
            }

            Item {
                id: picture
                visible: root.hasWell
                x: 10
                anchors.verticalCenter: parent.verticalCenter
                width: root.dominant ? 116 : (root.large ? 96 : 40)
                height: root.dominant ? 84 : (root.large ? 54 : 40)
                Image {
                    id: art
                    anchors.fill: parent
                    visible: false
                    asynchronous: true
                    cache: true
                    fillMode: root.large && !root.dominant ? Image.PreserveAspectCrop : Image.PreserveAspectFit
                    // Decoded no larger than it is shown, whatever the file is.
                    sourceSize.width: width * 2
                    sourceSize.height: height * 2
                    source: root.imageUrl(root.imagePath, root.imageRevision)
                }
                Rectangle { id: round; anchors.fill: parent; radius: 8; visible: false; layer.enabled: true }
                MultiEffect {
                    visible: root.visual !== null
                    anchors.fill: parent
                    source: art
                    maskEnabled: true
                    maskSource: round
                    opacity: art.status === Image.Ready ? 1 : 0
                    Behavior on opacity { NumberAnimation { duration: Theme.animate } }
                }
                Rectangle {
                    visible: badge.status === Image.Ready
                    anchors.bottom: parent.bottom
                    anchors.right: parent.right
                    width: 22
                    height: 22
                    radius: 5
                    color: Theme.raised
                    Image {
                        id: badge
                        anchors.fill: parent
                        anchors.margins: 3
                        asynchronous: true
                        fillMode: Image.PreserveAspectFit
                        sourceSize.width: 32
                        sourceSize.height: 32
                        source: root.imageUrl(root.badgePath, root.badgeRevision)
                    }
                }
                Rectangle {
                    visible: root.graphWell
                    anchors.fill: parent
                    radius: 8
                    color: Theme.raised
                    Spark {
                        anchors.fill: parent
                        samples: root.series ? root.series.samples : []
                        tint: Theme.status(root.status ? root.status.level : "")
                    }
                }
            }
            Text {
                renderType: Text.NativeRendering
                font.hintingPreference: Font.PreferFullHinting
                id: glyph
                visible: !root.graphWell && (!root.visual || (art.status === Image.Null || art.status === Image.Error))
                    && root.note === ""
                x: 10
                anchors.verticalCenter: parent.verticalCenter
                text: root.spec ? root.spec.glyph : ""
                textFormat: Text.PlainText
                // A status is a second cue beside its words (§10.4).
                color: root.status ? Theme.status(root.status.level) : Theme.kindGlyph(root.spec ? root.spec.glyph : "")
                font.family: Theme.family
                font.pixelSize: 20
            }
            Column {
                visible: root.note === ""
                anchors.verticalCenter: parent.verticalCenter
                x: root.leading
                width: parent.width - root.leading - markers.width - root.gaugeWidth - 16
                Text {
                    renderType: Text.NativeRendering
                    font.hintingPreference: Font.PreferFullHinting
                    width: parent.width
                    text: root.spec ? root.marked(root.spec.primary, root.spec.primary_matches) : ""
                    textFormat: root.spec && root.spec.primary_matches && root.spec.primary_matches.length > 0 ? Text.StyledText : Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    color: Theme.text
                    font.family: Theme.family
                    font.pixelSize: Theme.textSize
                }
                Repeater {
                    model: root.supporting.slice(0, 3)
                    delegate: Text {
                        required property string modelData
                        required property int index
                        readonly property var found: root.linesRanges(index)
                        width: parent.width
                        text: found.length > 0 ? root.marked(modelData, found) : modelData
                        textFormat: found.length > 0 ? Text.StyledText : Text.PlainText
                        elide: Text.ElideRight
                        maximumLineCount: 1
                        color: Theme.muted
                        font.family: Theme.family
                        font.pixelSize: Theme.smallSize
                    }
                }
            }
            // A bar filled to a fraction, or a small graph, before the markers.
            Item {
                visible: root.gaugeWidth > 0
                anchors.right: meterWordsText.visible ? meterWordsText.left : markers.left
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                width: 48
                height: 18
                Rectangle {
                    visible: root.meter !== null
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width
                    height: 4
                    radius: 2
                    color: Theme.cursor
                    Rectangle {
                        width: parent.width * (root.meter ? root.meter.permille / 1000 : 0)
                        height: parent.height
                        radius: 2
                        color: Theme.status(root.status ? root.status.level : "Active")
                        Behavior on width { NumberAnimation { duration: Theme.animate; easing.type: Easing.OutCubic } }
                    }
                }
                Spark {
                    visible: root.sparkTrailing
                    anchors.fill: parent
                    samples: root.series ? root.series.samples : []
                    tint: Theme.status(root.status ? root.status.level : "")
                }
            }
            TextMetrics {
                id: levelSlot
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
                text: "100%"
            }
            TextMetrics {
                id: meterSlot
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
                text: "-99 dB"
            }
            Text {
                id: meterWordsText
                renderType: Text.NativeRendering
                font.hintingPreference: Font.PreferFullHinting
                visible: root.wordedMeter
                anchors.right: markers.left
                anchors.rightMargin: markers.text === "" ? 0 : 8
                anchors.verticalCenter: parent.verticalCenter
                width: meterSlot.width
                horizontalAlignment: Text.AlignRight
                text: root.meterWords
                textFormat: Text.PlainText
                color: Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
            }
            Text {
                renderType: Text.NativeRendering
                font.hintingPreference: Font.PreferFullHinting
                id: markers
                anchors.right: parent.right
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                // Beside a meter the level has a slot of its own width, so the bars
                // of every row stand at the same place.
                width: root.wordedMeter ? Math.max(implicitWidth, levelSlot.width) : implicitWidth
                horizontalAlignment: Text.AlignRight
                text: root.markerText
                textFormat: Text.PlainText
                color: Theme.muted
                font.family: Theme.family
                font.pixelSize: Theme.smallSize
            }
        }
        HoverHandler { id: hover }
        TapHandler { enabled: root.note === ""; onTapped: root.picked() }
    }
}
