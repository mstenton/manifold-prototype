//! §12.5, and `docs/notes/config-and-query-language.md`: a config file with a
//! saved search and a broken entry, end to end. The file is read, the search is
//! offered, choosing it fills the Entry, and the broken entry can be found. Nothing here is a stand-in: config, wiring,
//! Core, the Provider, the Adapter and the system Provider that offers `#cpu`
//! (it reads only /proc, so this test never looks at anything of the user's).
//!
//! The configuration is read once per process, so this is the only test in
//! this binary; the case with no file is `config_absent.rs`.

use std::fs;

use manifold_core::Intent;

#[test]
fn a_saved_search_is_offered_and_runs_and_a_bad_entry_is_shown() {
    let dir = std::env::temp_dir().join(format!("manifold-config-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("manifold")).unwrap();
    fs::write(
        dir.join("manifold/config.toml"),
        "[[search]]\nname = \"Busy cores\"\nquery = \"#cpu\"\n\
         [[search]]\nname = \"Broken\"\n",
    )
    .unwrap();
    // SAFETY: this is the only test in the process, and nothing has started a
    // thread that reads the environment yet.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        std::env::set_var("MANIFOLD_PROVIDER", "system,saved");
    }

    let mut core = manifold_wiring::core();
    manifold_wiring::begin(&mut core);
    std::thread::sleep(std::time::Duration::from_millis(200));

    // The broken entry is found by typing the start of `config`, with where and
    // why. (Core shows nothing for an empty query in a session of several
    // Providers, so it could not be a "first screen".)
    for character in "conf".chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let found: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| (card.spec.primary.clone(), card.spec.supporting.join(" ")))
        .collect();
    assert!(
        found
            .iter()
            .any(|(primary, said)| primary == "Config" && said.contains("search \"Broken\"")),
        "no Config card among {} cards",
        found.len()
    );
    for _ in 0..4 {
        core.handle_intent(Intent::DeleteBackward);
        core.render();
    }

    // Typing narrows to the search, and choosing it fills the Entry.
    for character in "Busy".chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let shown: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    // Ranking among Providers is Core's business and not this test's: move the
    // Cursor to the card, as a user would.
    let position = shown
        .iter()
        .position(|name| name == "Busy cores")
        .unwrap_or_else(|| panic!("the search is not among {} cards", shown.len()));
    for _ in 0..position {
        core.handle_intent(Intent::CursorDown);
        core.render();
    }
    core.handle_intent(Intent::Activate);
    let entry = core.render().entry;
    let tokens: Vec<_> = entry
        .tokens
        .iter()
        .map(|token| token.label.clone())
        .collect();
    assert_eq!(tokens.len(), 1, "one chip: {tokens:?}");
    // The chip is the Modifier the search holds, not the search itself: without
    // the Adapter, choosing it opens its actions and the Item becomes the chip.
    assert_ne!(tokens[0], "Busy cores", "the saved search was not applied");
    assert_eq!(
        entry.tail.to_string(),
        "",
        "and nothing of what was typed is left"
    );

    let _ = fs::remove_dir_all(&dir);
}
