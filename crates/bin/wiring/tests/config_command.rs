//! A command from the config, end to end: the file is read, the command is
//! offered on items of its kind under the name the user gave, and choosing it
//! starts the program with the item's name in one argument.
//!
//! The Counter Provider is the subject because it touches nothing of the user's.
//! Its item is called "Counter 0", with a space, so the argument that comes out
//! shows nothing was split. The configuration is read once per process, so this
//! is the only test in this binary.

use std::fs;

use manifold_core::Intent;

#[test]
fn a_command_is_offered_on_its_kind_and_starts_its_program() {
    let dir = std::env::temp_dir().join(format!("manifold-config-cmd-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("manifold")).unwrap();
    let ran = dir.join("ran");
    fs::create_dir_all(&ran).unwrap();
    let config = dir.join("manifold/config.toml");
    fs::write(
        &config,
        format!(
            "[[command]]\nname = \"Mark it\"\nfor = {{ kind = \"Counter\" }}\n\
             argv = [\"touch\", \"{}/seen-{{name}}\"]\n\
             [[command]]\nname = \"Copy it\"\nfor = {{ kind = \"Counter\" }}\n\
             outcome = \"copy\"\nargv = [\"true\"]\n",
            ran.display()
        ),
    )
    .unwrap();
    // The file is the user's own and not writable by others, as it must be.
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).unwrap();
    }
    // SAFETY: the only test in this process, before anything reads the environment.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        std::env::set_var("MANIFOLD_PROVIDER", "counter");
    }

    // `copy` is not available yet, and is reported and left out.
    let problems = manifold_wiring::config_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("Copy it"), "{problems:?}");

    let mut core = manifold_wiring::core();
    manifold_wiring::begin(&mut core);
    core.render();
    core.handle_intent(Intent::ShowActions);
    let offered: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert!(offered.contains(&"Mark it".to_string()), "{offered:?}");
    assert!(!offered.contains(&"Copy it".to_string()), "{offered:?}");

    let position = offered.iter().position(|name| name == "Mark it").unwrap();
    for _ in 0..position {
        core.handle_intent(Intent::CursorDown);
        core.render();
    }
    core.handle_intent(Intent::Activate);

    let made = ran.join("seen-Counter 0");
    let appeared = (0..150).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        made.exists()
    });
    assert!(
        appeared,
        "the program was not started with the item's name as one argument"
    );

    let _ = fs::remove_dir_all(&dir);
}
