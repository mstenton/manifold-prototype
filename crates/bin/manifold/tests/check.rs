//! `manifold config check`, on a config file of the test's own.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn a_config_is_checked_without_running_anything_it_names() {
    let dir = std::env::temp_dir().join(format!("manifold-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("manifold")).unwrap();
    let file = dir.join("manifold/config.toml");
    let ran = dir.join("ran");
    let check = |text: &str| {
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_manifold"))
            .args(["config", "check"])
            .env("XDG_CONFIG_HOME", &dir)
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };

    let command = format!(
        "[[command]]\nname = \"Touch\"\nfor = {{ kind = \"File\" }}\nargv = [\"touch\", \"{}\"]\n",
        ran.display()
    );
    let (code, said) = check(&command);
    assert_eq!(code, Some(0), "{said}");

    let (code, said) = check(&format!(
        "{command}[keys]\nplay = \"ctrl+a\"\n[[search]]\nname = \"bad\"\nquery = \"#nonesuch\"\n"
    ));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("[keys] play"), "{said}");
    assert!(said.contains("search \"bad\""), "{said}");
    assert!(!ran.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
