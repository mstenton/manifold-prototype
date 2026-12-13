import QtQuick
import QtTest
import "../logic.js" as Logic

// QT_QPA_PLATFORM=offscreen /usr/lib/qt6/bin/qmltestrunner -input frontends/quickshell/tests
TestCase {
    name: "ShellLogic"

    function entry(from, id) { return { from: from, card: { key: { Item: [id] } } }; }

    function test_the_line_follows_the_item_and_not_the_row() {
        const before = [entry("pinned", 1), entry("prompt", 2), entry("prompt", 3)];
        const at = Logic.follow(before, null, 1);
        compare(at.index, 1);
        const after = [entry("pinned", 1), entry("prompt", 9), entry("prompt", 2)];
        compare(Logic.follow(after, at.pick, at.index).index, 2);
    }

    function test_the_nearest_row_takes_over_from_an_item_that_has_gone() {
        const at = Logic.follow([entry("prompt", 1), entry("prompt", 2)], null, 1);
        const after = Logic.follow([entry("prompt", 1)], at.pick, at.index);
        compare(after.index, 0);
        compare(Logic.follow([], after.pick, 0).pick, null);
    }

    function test_the_same_key_in_another_session_is_another_item() {
        const at = Logic.follow([entry("prompt", 1)], null, 0);
        compare(Logic.follow([entry("pinned", 1), entry("prompt", 1)], at.pick, 0).index, 1);
    }

    function test_a_character_beyond_the_first_plane_is_one_character() {
        const keys = Logic.keysOf(0, "a\ud83d\ude00", Qt.NoModifier);
        compare(keys.length, 2);
        compare(keys[1].code.Char, "\ud83d\ude00");
    }

    function test_meta_and_alt_chords_say_nothing() {
        compare(Logic.keysOf(Qt.Key_T, "t", Qt.MetaModifier).length, 0);
        compare(Logic.keysOf(Qt.Key_Return, "\r", Qt.AltModifier).length, 0);
        compare(Logic.keysOf(Qt.Key_A, "\u0001", Qt.ControlModifier)[0].code.Char, "a");
    }

    function test_every_reason_has_words() {
        for (const reason of ["NotInstalled", "NotRunning", "Disabled", "TimedOut", "Failed", "NotApplicable"])
            verify(Logic.why(reason) !== "");
    }

    function test_caret_is_counted_in_bytes_on_the_wire() {
        // a, two bytes, three, four (two UTF-16 units), b.
        const text = "a\u00e9\u20ac\ud83d\ude00b";
        compare(Logic.unitsAt(text, 0), 0);
        compare(Logic.unitsAt(text, 1), 1);
        compare(Logic.unitsAt(text, 3), 2);
        compare(Logic.unitsAt(text, 6), 3);
        compare(Logic.unitsAt(text, 10), 5);
        compare(Logic.unitsAt(text, 99), text.length);
    }
}
