//! §11.3, §12: a Modifier that takes a typed value, end to end. The files
//! Provider says `#size` needs a Size and `#modified` needs an Age; a
//! separate Provider of values turns what is typed into one. Neither names
//! the other, and Core is the only thing that knows both exist (§5.2).

use std::{
    fs::{self, File},
    path::PathBuf,
    time::{Duration, SystemTime},
};

use manifold_core::{Core, Intent};
use manifold_provider_files::FilesProvider;
use manifold_provider_values::ValuesProvider;

struct Directory(PathBuf);

impl Directory {
    /// `big.bin` is 20 kB, `small.txt` 10 B and `old.txt` a month old.
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("manifold-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("folder")).unwrap();
        fs::write(path.join("big.bin"), vec![0u8; 20_000]).unwrap();
        fs::write(path.join("small.txt"), b"0123456789").unwrap();
        fs::write(path.join("old.txt"), b"old").unwrap();
        File::options()
            .write(true)
            .open(path.join("old.txt"))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(30 * 86_400))
            .unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn core(directory: &Directory) -> Core {
    let mut core = Core::new(
        vec![Box::new(FilesProvider::from_dir(&directory.0).unwrap())],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    core.add_value_provider(Box::new(ValuesProvider));
    core
}

fn type_in(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
}

fn tokens_and_tail(core: &mut Core) -> (Vec<String>, String) {
    let presentation = core.render();
    (
        presentation
            .entry
            .tokens
            .iter()
            .map(|token| token.label.clone())
            .collect(),
        presentation.entry.tail.to_string(),
    )
}

fn shown(core: &mut Core) -> Vec<String> {
    let mut names: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    names.sort();
    names
}

#[test]
fn a_size_modifier_filters_a_listing_by_the_value_typed_into_it() {
    let directory = Directory::new("size");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>10kB) ");
    assert_eq!(
        tokens_and_tail(&mut core),
        (vec!["size:>10kB".to_string()], String::new())
    );
    assert_eq!(shown(&mut core), ["big.bin"]);
}

#[test]
fn the_other_side_of_a_size_keeps_the_small_files_and_never_a_folder() {
    let directory = Directory::new("size-below");
    let mut core = core(&directory);
    type_in(&mut core, "#size(<10kB) ");
    assert_eq!(shown(&mut core), ["old.txt", "small.txt"]);
}

#[test]
fn an_age_modifier_filters_by_how_long_ago_a_file_changed() {
    let directory = Directory::new("age");
    let mut core = core(&directory);
    type_in(&mut core, "#modified(>2w) ");
    assert_eq!(shown(&mut core), ["old.txt"]);

    let mut recent = self::core(&directory);
    type_in(&mut recent, "#modified(<2w) ");
    assert_eq!(shown(&mut recent), ["big.bin", "folder", "small.txt"]);
}

#[test]
fn two_values_narrow_together() {
    let directory = Directory::new("both");
    let mut core = core(&directory);
    type_in(&mut core, "#size(<10kB) #modified(>2w) ");
    assert_eq!(shown(&mut core), ["old.txt"]);
}

#[test]
fn a_value_that_means_nothing_stays_text_and_commits_nothing() {
    let directory = Directory::new("nonsense");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>10xyz) ");
    assert_eq!(
        tokens_and_tail(&mut core),
        (Vec::new(), "#size(>10xyz) ".to_string())
    );
}

#[test]
fn choosing_a_modifier_that_needs_a_value_opens_its_parenthesis_instead_of_committing() {
    let directory = Directory::new("open");
    let mut core = core(&directory);
    type_in(&mut core, "#siz");
    core.handle_intent(Intent::Complete);
    assert_eq!(
        tokens_and_tail(&mut core),
        (Vec::new(), "#size(".to_string())
    );

    let mut spaced = self::core(&directory);
    type_in(&mut spaced, "#size ");
    assert_eq!(
        tokens_and_tail(&mut spaced),
        (Vec::new(), "#size(".to_string())
    );
}

#[test]
fn a_half_typed_value_is_offered_completions_that_commit_when_chosen() {
    let directory = Directory::new("complete");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>10k");
    let offered: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert_eq!(offered, ["#size(>10k)", "#size(>10kb)"]);
    core.handle_intent(Intent::Complete);
    assert_eq!(
        tokens_and_tail(&mut core),
        (vec!["size:>10k".to_string()], String::new())
    );
    assert_eq!(shown(&mut core), ["big.bin"]);
}

#[test]
fn without_a_provider_of_values_the_modifier_is_offered_but_cannot_be_given_one() {
    let directory = Directory::new("absent");
    let mut core = Core::new(
        vec![Box::new(FilesProvider::from_dir(&directory.0).unwrap())],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    type_in(&mut core, "#size(>10kB) ");
    assert_eq!(
        tokens_and_tail(&mut core),
        (Vec::new(), "#size(>10kB) ".to_string())
    );
}
