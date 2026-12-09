//! The editor roles together (§4), against a made-up editor: `sh` answers in
//! the client's place and nothing is started.

use std::{fs, path::PathBuf};

use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_editor::EditorAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator_emacs::EmacsIntegrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_provider_editor::EditorProvider;
use manifold_provider_files::FilesProvider;

/// Answers each question with a fixed reply, told apart by what it asks.
fn client(root: &std::path::Path) -> Vec<String> {
    let open = root.join("plan.org");
    let script = root.join("client");
    fs::write(
        &script,
        format!(
            r#"for form; do :; done
case "$form" in
  *buffer-list*) printf '"b\\tplan.org\\t{open}\\t0"' ;;
  *org-map-entries*) printf '""' ;;
  *journal*) printf '"task\\tTask\\t/notes/inbox.org"' ;;
  *) printf '"ok"' ;;
esac
"#,
            open = open.display()
        ),
    )
    .unwrap();
    vec!["sh".to_string(), script.display().to_string()]
}

fn made_up(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("manifold-editor-{name}-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("plan.org"), "* a quixotic scheme\n").unwrap();
    root
}

fn core(root: &std::path::Path, files: bool) -> Core {
    let mut providers: Vec<Box<dyn manifold_provider::Provider>> =
        vec![Box::new(EditorProvider::default())];
    if files {
        providers.push(Box::new(FilesProvider::from_dir(root).unwrap()));
    }
    Core::new(
        providers,
        vec![
            Box::new(EditorAdapter),
            Box::new(FileAdapter),
            Box::new(ContainerAdapter),
        ],
        vec![
            Box::new(EmacsIntegrator::new(client(root))),
            Box::new(FilesystemIntegrator::default()),
        ],
    )
    .unwrap()
}

#[test]
fn a_buffer_on_a_file_offers_what_a_buffer_and_a_file_do() {
    let root = made_up("actions");
    let mut core = core(&root, true);
    let found = core.set_buffer("plan");
    assert_eq!(found.cards.len(), 1, "one card for the buffer and its file");

    core.handle_intent(Intent::ShowActions);
    let labels: Vec<String> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();

    for label in ["Switch to", "Edit", "Copy", "Delete", "Folder in editor"] {
        let offered = labels.iter().filter(|shown| *shown == label).count();
        assert_eq!(offered, 1, "{label} in {labels:?}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_card_for_a_buffer_still_says_what_was_found_inside_the_file() {
    let root = made_up("matched");
    let mut core = core(&root, true);
    // The name does not match, so only the contents surface it.
    let found = core.set_buffer("quixotic");

    assert_eq!(found.cards.len(), 1);
    assert_eq!(found.cards[0].spec.supporting, ["1: * a quixotic scheme"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_is_typed_into_capture_becomes_the_card() {
    let root = made_up("capture");
    let mut core = core(&root, false);
    core.render();
    core.handle_intent(Intent::Activate);
    core.render();
    for character in "Water the plants !fri".chars() {
        core.handle_intent(Intent::Insert(character));
    }

    let cards = core.render().cards.to_vec();

    assert!(cards.iter().any(|card| {
        card.spec.primary == "Water the plants"
            && card.spec.supporting == ["Task in inbox.org · scheduled fri"]
    }));
    fs::remove_dir_all(root).unwrap();
}
