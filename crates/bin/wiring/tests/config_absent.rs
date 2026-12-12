//! No config file is the complete default (`docs/notes/config-and-query-language.md`).
//! The default session must be exactly what it was before configuration
//! existed: no saved-searches Provider, no problem to find.
//!
//! The configuration is read once per process, so this is the only test here.

use manifold_core::Intent;

#[test]
fn no_config_file_is_the_session_there_always_was() {
    let dir = std::env::temp_dir().join(format!("manifold-noconfig-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: this is the only test in the process.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        std::env::set_var("MANIFOLD_PROVIDER", "system");
    }

    assert!(manifold_wiring::config_problems().is_empty());

    let mut core = manifold_wiring::core();
    let first: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert!(
        !first.iter().any(|primary| primary == "Config"),
        "{first:?}"
    );

    // Typing still works, as it did.
    core.handle_intent(Intent::Insert('a'));
    core.render();

    let _ = std::fs::remove_dir_all(&dir);
}
