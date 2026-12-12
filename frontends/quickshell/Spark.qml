import QtQuick

// A graph of recent values (thousandths, oldest first), newest at the right, so
// one filling up grows in from the right and nothing rescales as it does.
Canvas {
    id: root
    property var samples: []
    property color tint: Theme.text
    readonly property int most: 24
    onSamplesChanged: requestPaint()
    onTintChanged: requestPaint()
    onWidthChanged: requestPaint()
    onPaint: {
        const ctx = getContext("2d");
        ctx.reset();
        const list = samples.slice(-most);
        if (list.length < 2) return;
        const pad = 3, w = width - 2 * pad, h = height - 2 * pad;
        const step = w / (most - 1);
        const x0 = pad + (most - list.length) * step;
        const at = i => ({ x: x0 + i * step, y: pad + h * (1 - Math.min(1000, list[i]) / 1000) });
        ctx.beginPath();
        ctx.moveTo(at(0).x, pad + h);
        for (let i = 0; i < list.length; i++) ctx.lineTo(at(i).x, at(i).y);
        ctx.lineTo(at(list.length - 1).x, pad + h);
        ctx.closePath();
        ctx.fillStyle = Qt.rgba(tint.r, tint.g, tint.b, 0.22);
        ctx.fill();
        ctx.beginPath();
        ctx.moveTo(at(0).x, at(0).y);
        for (let i = 1; i < list.length; i++) ctx.lineTo(at(i).x, at(i).y);
        ctx.strokeStyle = tint;
        ctx.lineWidth = 1.5;
        ctx.stroke();
    }
}
