import QtQuick
import Quickshell
import Quickshell.Io

// One session with the daemon: what the Rust launcher's `RemoteSession` is, in
// QML. It speaks the daemon's JSON lines (crates/session, protocol version 1)
// and holds the latest frame. The shell is a view of this and decides nothing.
//
// Keys are not interpreted here. A key press is a question to Core (`Resolve`),
// whose answer is an Intent, so the same key can mean different things on
// different screens and the table lives in one place (§9.5).
Scope {
    id: root

    // What to ask for.
    property string role: "Launcher"
    property var providers: null
    property var start: null
    property var environment: null
    // Whether this session should exist. Turning it off drops the connection.
    property bool wanted: false

    // What it is now.
    property var frame: null
    readonly property bool ready: frame !== null
    property bool ended: false
    property string failure: ""

    signal framed()
    signal gone()

    readonly property string path: (Quickshell.env("XDG_RUNTIME_DIR") || "") + "/manifold/daemon.sock"
    readonly property int version: 1

    // Keys wait here until the one before has been answered.
    property var keys: []
    property bool working: false
    property bool wantFrame: false

    // Set once every property has its value: a Hello made while the others were
    // still being assigned would ask for the wrong session.
    property bool built: false
    Component.onCompleted: {
        built = true;
        if (wanted) connect();
    }

    onWantedChanged: {
        if (!built) return;
        if (wanted) {
            ended = false;
            failure = "";
            connect();
        } else {
            drop();
        }
    }

    // The connection in use. Each one is a new Socket, never the old one asked
    // to disconnect and connect again in the same turn (which does nothing: it
    // never goes down, so no new Hello is sent and the session stays whatever it
    // was). A socket that has been dropped is ignored from then on.
    property var socket: null

    function connect() {
        drop();
        socket = connection.createObject(root, { path: path });
        socket.connected = true;
    }

    function drop() {
        retry.stop();
        keys = [];
        pending = [];
        working = false;
        wantFrame = false;
        frame = null;
        if (socket !== null) {
            const old = socket;
            socket = null;
            old.connected = false;
            old.destroy();
        }
    }

    function send(message) {
        if (socket === null) return;
        socket.write(JSON.stringify(message) + "\n");
        socket.flush();
    }

    function hello() {
        send({ Hello: {
            version: version,
            role: role,
            providers: providers,
            start: start,
            attach: false,
            initial_query: null,
            environment: environment
        } });
    }

    // A key, as the neutral vocabulary says it (crates/vocab/src/key.rs).
    function press(key) {
        keys.push(key);
        pump();
    }

    function pump() {
        if (working || !ready) return;
        if (keys.length === 0) {
            if (wantFrame) {
                wantFrame = false;
                working = true;
                send("Render");
            }
            return;
        }
        working = true;
        send({ Resolve: keys.shift() });
    }

    // An Intent made without a key (pointing, cycling). It waits for the
    // session if it is not up yet, so a gesture made as it opens is not lost.
    function intent(i) {
        pending.push(i);
        flush();
    }
    property var pending: []
    function flush() {
        if (working || !ready || pending.length === 0) { pump(); return; }
        working = true;
        send({ Intent: pending.shift() });
    }

    function report(cards) {
        if (!ready) return;
        send({ Visibility: { cards: cards, context_panel: frame !== null && frame.panel !== null } });
    }

    function accept(message) {
        if (message === "Changed") {
            wantFrame = true;
            pump();
            return;
        }
        if (message.Welcome !== undefined) {
            frame = message.Welcome;
            framed();
            flush();
        } else if (message.Resolved !== undefined) {
            const intent = message.Resolved;
            if (intent === null) {
                working = false;
                pump();
            } else {
                send({ Intent: intent });
            }
        } else if (message.Ack !== undefined) {
            if (message.Ack.exited) {
                ended = true;
                gone();
                return;
            }
            wantFrame = true;
            working = false;
            flush();
        } else if (message.Frame !== undefined) {
            frame = message.Frame;
            working = false;
            framed();
            flush();
        } else if (message.Refused !== undefined) {
            failure = message.Refused;
            console.warn("manifold: the daemon refused the " + role + " session: " + failure);
            gone();
        }
    }

    Component {
        id: connection
        Socket {
            id: link
            parser: SplitParser {
                splitMarker: "\n"
                onRead: line => {
                    if (root.socket !== link) return;
                    let message;
                    try {
                        message = JSON.parse(line);
                    } catch (error) {
                        root.failure = "the daemon sent something that is not JSON";
                        return;
                    }
                    root.accept(message);
                }
            }
            onConnectedChanged: {
                // Only the connection in use speaks for the session.
                if (root.socket !== link) return;
                if (connected) {
                    root.hello();
                } else {
                    const lost = root.ready;
                    root.working = false;
                    root.frame = null;
                    root.socket = null;
                    if (!root.wanted || root.ended) return;
                    if (lost) {
                        // A session that had begun and was cut off was replaced by a
                        // newer one of its role, or the daemon went away. Retrying
                        // here would take the screen back from whoever has it, so
                        // this says so and the shell decides.
                        root.ended = true;
                        root.gone();
                    } else {
                        // Never began: the daemon is not up yet.
                        retry.restart();
                    }
                }
            }
        }
    }

    // A question the daemon never answers must not hold every key behind it
    // for good: after a while the session asks again for where things are and
    // carries on, so the next key is heard.
    Timer {
        id: watchdog
        interval: 2000
        running: root.working
        repeat: false
        onTriggered: {
            console.warn("manifold: the daemon did not answer the " + root.role + " session; carrying on");
            root.working = false;
            root.wantFrame = true;
            root.flush();
        }
    }

    Timer {
        id: retry
        interval: 2000
        onTriggered: if (root.wanted) root.connect()
    }
}
