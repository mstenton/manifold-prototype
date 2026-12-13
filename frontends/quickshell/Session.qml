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
    // Whether the session is about the window in front of it (§8.3).
    property bool attach: false
    // Whether each connection asks for the presets, so that what is known of
    // them is as new as the newest session.
    property bool learns: false
    // Whether this session should exist. Turning it off drops the connection.
    property bool wanted: false

    // What it is now.
    property var frame: null
    readonly property bool ready: frame !== null
    // Nothing asked is still unanswered, so `frame` is as things stand.
    // A function: the queue is changed in place, which no binding would see.
    function settled() { return !working && !wantFrame && queue.length === 0; }
    property bool ended: false
    property string failure: ""

    signal framed()
    signal gone()
    // The ways in that have names, when this session has asked for them.
    signal presets(var list)

    readonly property string path: (Quickshell.env("XDG_RUNTIME_DIR") || "") + "/manifold/daemon.sock"
    readonly property int version: 1

    // Keys and Intents wait here, in the order they were made, until the one
    // before has been answered.
    property var queue: []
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
        queue = [];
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
            attach: attach,
            initial_query: null,
            environment: environment
        } });
    }

    // A key, as the neutral vocabulary says it (crates/vocab/src/key.rs).
    function press(key) {
        queue.push({ key: key });
        pump();
    }

    // An Intent made without a key (pointing, cycling). It waits for the
    // session if it is not up yet, so a gesture made as it opens is not lost.
    function intent(i) {
        queue.push({ intent: i });
        pump();
    }

    function pump() {
        if (working || !ready) return;
        if (queue.length === 0) {
            if (wantFrame) {
                wantFrame = false;
                working = true;
                send("Render");
            }
            return;
        }
        working = true;
        const next = queue.shift();
        if (next.presets) send("Presets");
        else send(next.key !== undefined ? { Resolve: next.key } : { Intent: next.intent });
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
            if (learns) queue.push({ presets: true });
            pump();
        } else if (message.Resolved !== undefined) {
            const intent = message.Resolved;
            if (intent === null) {
                working = false;
                pump();
            } else {
                send({ Intent: intent });
            }
        } else if (message.Presets !== undefined) {
            working = false;
            presets(message.Presets);
            pump();
        } else if (message.Ack !== undefined) {
            if (message.Ack.exited) {
                ended = true;
                gone();
                return;
            }
            wantFrame = true;
            working = false;
            pump();
        } else if (message.Frame !== undefined) {
            frame = message.Frame;
            working = false;
            framed();
            pump();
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

    // A question the daemon never answers must not hold every key behind it for
    // good. The answer may still come, and would then be taken for the answer to
    // the next question, so the connection is given up rather than reused.
    Timer {
        id: watchdog
        interval: 5000
        running: root.working
        repeat: false
        onTriggered: {
            console.warn("manifold: the daemon did not answer the " + root.role + " session; dropping it");
            root.ended = true;
            root.drop();
            root.gone();
        }
    }

    Timer {
        id: retry
        interval: 2000
        onTriggered: if (root.wanted) root.connect()
    }
}
