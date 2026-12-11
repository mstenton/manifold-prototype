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

/// A client whose editor has `plan.org` open and has edited `notes.txt` lately.
fn client_with_a_recent_file(root: &std::path::Path) -> Vec<String> {
    let script = root.join("client-recent");
    fs::write(
        &script,
        format!(
            r#"for form; do :; done
case "$form" in
  *buffer-list*) printf '"b\\tplan.org\\t{open}\\t0\\nr\\t{recent}"' ;;
  *org-map-entries*) printf '""' ;;
  *) printf '"ok"' ;;
esac
"#,
            open = root.join("plan.org").display(),
            recent = root.join("notes.txt").display(),
        ),
    )
    .unwrap();
    vec!["sh".to_string(), script.display().to_string()]
}

/// §13.1, §13.3, §11: a recent file in the editor is also a text file, so its
/// Layer is the file's as well as the editor's — what the file is, what is
/// related to it, what can be done to it — with the editor adding its own.
#[test]
fn a_recent_file_in_the_editor_is_also_a_file() {
    let root = made_up("recent");
    fs::write(root.join("notes.txt"), "one\ntwo\n").unwrap();
    let mut core = Core::new(
        vec![
            Box::new(EditorProvider::default()),
            Box::new(FilesProvider::from_dir(&root).unwrap()),
        ],
        vec![
            Box::new(EditorAdapter),
            Box::new(FileAdapter),
            Box::new(ContainerAdapter),
        ],
        vec![
            Box::new(EmacsIntegrator::new(client_with_a_recent_file(&root))),
            Box::new(FilesystemIntegrator::default()),
        ],
    )
    .unwrap();
    let found = core.set_buffer("notes.txt");
    assert!(
        found
            .cards
            .iter()
            .any(|card| card.spec.primary == "notes.txt"),
        "the recent file is found"
    );
    core.handle_intent(Intent::Complete);

    let shown = core.render();
    let panel = shown.panel.expect("the item Layer has a panel");
    let said: Vec<(String, String)> = panel
        .spec
        .fields
        .iter()
        .map(|field| (field.label.clone(), field.value.value.clone()))
        .collect();
    let has = |label: &str| said.iter().any(|(shown, _)| shown == label);
    // The editor's own.
    assert!(has("In Emacs"), "{said:?}");
    assert!(has("Recent"), "{said:?}");
    // The file's, said by the files Provider about an item it did not emit.
    for label in ["Path", "Size", "Lines", "Modified", "Permissions"] {
        assert!(has(label), "{label} in {said:?}");
    }
    assert!(
        said.contains(&("Lines".to_string(), "2".to_string())),
        "{said:?}"
    );
    // The editor's come first: it is what listed the file.
    let at = |label: &str| said.iter().position(|(shown, _)| shown == label).unwrap();
    assert!(at("In Emacs") < at("Path"), "{said:?}");

    let labels: Vec<String> = shown.cards.iter().map(|c| c.spec.primary.clone()).collect();
    for action in ["Edit", "Copy", "Delete"] {
        assert!(
            labels.iter().any(|label| label == action),
            "{action} in {labels:?}"
        );
    }
    // Related: the folder it is in, offered by the files Provider.
    let headings: Vec<_> = shown
        .sections
        .iter()
        .filter_map(|section| section.heading.as_deref())
        .collect();
    assert_eq!(headings, ["Actions", "Related"]);
    fs::remove_dir_all(root).unwrap();
}
