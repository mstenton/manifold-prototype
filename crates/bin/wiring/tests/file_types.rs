//! §4.2, §12: a file-type Modifier (`#image`, `#lua`) is declarative: it means
//! "has this type's facet", so Core composes it and hands it to the files
//! Provider as `Conditions`, and does not forward its id. These tests go
//! through Core because that is the path that changed: the Provider's own
//! tests call it with the ids directly and cannot see a filter go missing.

use std::{fs, path::PathBuf, time::Duration};

use manifold_core::{Core, Intent};
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_provider_files::FilesProvider;

struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("manifold-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("picture.png"), vec![0u8; 20_000]).unwrap();
        fs::write(path.join("script.lua"), b"print(1)").unwrap();
        fs::write(path.join("notes.txt"), b"hello").unwrap();
        fs::write(path.join("unknown.zzzzz"), b"?").unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn core(directory: &Directory) -> Core {
    Core::new(
        vec![Box::new(FilesProvider::from_dir(&directory.0).unwrap())],
        Vec::new(),
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .unwrap()
}

fn type_in(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
}

fn shown(core: &mut Core) -> Vec<String> {
    std::thread::sleep(Duration::from_millis(300));
    core.render();
    let mut names: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    names.sort();
    names
}

/// The tests need the machine's MIME database, as the Provider's own do.
fn have_mime_database() -> bool {
    let there = std::path::Path::new("/usr/share/mime/globs2").exists();
    if !there {
        eprintln!("skipped: no shared MIME database on this machine");
    }
    there
}

#[test]
fn a_family_type_keeps_only_files_of_that_family() {
    if !have_mime_database() {
        return;
    }
    let directory = Directory::new("type-family");
    let mut core = core(&directory);
    type_in(&mut core, "#image ");
    assert_eq!(shown(&mut core), ["picture.png"]);
}

#[test]
fn a_specific_type_keeps_only_that_type() {
    if !have_mime_database() {
        return;
    }
    let directory = Directory::new("type-lua");
    let mut core = core(&directory);
    type_in(&mut core, "#lua ");
    assert_eq!(shown(&mut core), ["script.lua"]);
}

#[test]
fn a_type_composes_with_another_declarative_modifier() {
    if !have_mime_database() {
        return;
    }
    let directory = Directory::new("type-and-size");
    let mut core = core(&directory);
    type_in(&mut core, "#text #largest ");
    assert_eq!(shown(&mut core), ["notes.txt", "script.lua"]);
}

#[test]
fn two_types_that_no_file_is_both_of_leave_nothing() {
    if !have_mime_database() {
        return;
    }
    let directory = Directory::new("type-both");
    let mut core = core(&directory);
    type_in(&mut core, "#image #lua ");
    assert_eq!(shown(&mut core), Vec::<String>::new());
}

#[test]
fn the_type_prunes_the_search_and_not_only_what_comes_back() {
    if !have_mime_database() {
        return;
    }
    // Core checks what a Provider returns (`Conditions::refutes`), which alone
    // would pass every test above on a small directory. It cannot find a match
    // the Provider cut to fit its limit: with more non-matches than the limit,
    // only a Provider that filters during the walk still has the picture.
    let directory = Directory::new("type-prunes");
    for number in 0..120 {
        fs::write(directory.0.join(format!("a{number:03}.txt")), b"x").unwrap();
    }
    fs::write(directory.0.join("zz-last.png"), vec![0u8; 100]).unwrap();
    let mut core = core(&directory);
    type_in(&mut core, "#image ");
    assert_eq!(shown(&mut core), ["picture.png", "zz-last.png"]);
}
