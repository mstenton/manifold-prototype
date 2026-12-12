import QtQuick

// The colour of a picture: its average, read once from an 8x8 copy and
// remembered by path, so anything built again later has it at once. `rgb` is
// [r, g, b] in 0..255 or null; it keeps the last picture's colour while the
// next is being read, so a change of picture is a change of colour and never a
// flash through none.
Item {
    id: root
    property string path: ""
    property var rgb: null
    width: 0
    height: 0

    onPathChanged: refresh()
    Component.onCompleted: refresh()

    function refresh() {
        if (path === "") { rgb = null; return; }
        const known = Theme.tints[path];
        if (known) { rgb = known; return; }
        sampler.url = "file://" + path;
        sampler.loadImage(sampler.url);
    }

    Canvas {
        id: sampler
        visible: false
        width: 8
        height: 8
        property string url: ""
        onImageLoaded: requestPaint()
        onPaint: {
            if (url === "" || !isImageLoaded(url)) return;
            const ctx = getContext("2d");
            ctx.clearRect(0, 0, 8, 8);
            ctx.drawImage(url, 0, 0, 8, 8);
            const data = ctx.getImageData(0, 0, 8, 8).data;
            let r = 0, g = 0, b = 0, n = 0;
            for (let i = 0; i < data.length; i += 4) {
                if (data[i + 3] < 128) continue;
                r += data[i]; g += data[i + 1]; b += data[i + 2]; n++;
            }
            if (n === 0 || url !== "file://" + root.path) return;
            const found = [r / n, g / n, b / n];
            Theme.tints[root.path] = found;
            root.rgb = found;
        }
    }
}
