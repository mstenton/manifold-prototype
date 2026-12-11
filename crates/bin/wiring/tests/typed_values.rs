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
use manifold_integrator_filesystem::FilesystemIntegrator;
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
        fs::write(path.join("folder/deep.bin"), vec![0u8; 30_000]).unwrap();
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
        vec![Box::new(FilesystemIntegrator::default())],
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
    // The tree walk answers from a background snapshot, so give it a moment.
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

#[test]
fn a_size_modifier_filters_a_listing_by_the_value_typed_into_it() {
    let directory = Directory::new("size");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>10kB) ");
    assert_eq!(
        tokens_and_tail(&mut core),
        (vec!["Size over 10 kB".to_string()], String::new())
    );
    assert_eq!(shown(&mut core), ["big.bin", "deep.bin"]);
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
    assert_eq!(
        shown(&mut recent),
        ["big.bin", "deep.bin", "folder", "small.txt"]
    );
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
        (vec!["Size over 10 kB".to_string()], String::new())
    );
    assert_eq!(shown(&mut core), ["big.bin", "deep.bin"]);
}

#[test]
fn a_value_reaches_files_buried_in_folders_and_still_narrows_by_name() {
    let directory = Directory::new("deep");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>10kB) deep");
    assert_eq!(shown(&mut core), ["deep.bin"]);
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

/// What each card shows: the typed form, then what it means.
fn cards_with_meaning(core: &mut Core) -> Vec<(String, Vec<String>)> {
    core.render()
        .cards
        .iter()
        .map(|card| (card.spec.primary.clone(), card.spec.supporting.clone()))
        .collect()
}

#[test]
fn moving_through_a_value_reads_in_plain_words_at_every_step() {
    let directory = Directory::new("words");
    let mut core = core(&directory);

    // Naming it: what it is for, not how it is stored.
    type_in(&mut core, "#siz");
    assert_eq!(
        cards_with_meaning(&mut core),
        [(
            "#size".to_string(),
            vec!["Size · Filter by file size".to_string()]
        )]
    );

    // Choosing it: a menu to move through, each said as it will be understood.
    core.handle_intent(Intent::Complete);
    let menu = cards_with_meaning(&mut core);
    assert_eq!(menu.len(), 6);
    assert_eq!(
        menu[0],
        (
            "#size(>100kB)".to_string(),
            vec!["Size over 100 kB".to_string()]
        )
    );
    assert_eq!(
        menu[3],
        (
            "#size(<100kB)".to_string(),
            vec!["Size under 100 kB".to_string()]
        )
    );

    // Typing into it: the meaning follows what is typed.
    type_in(&mut core, ">2.5m");
    assert_eq!(
        cards_with_meaning(&mut core)[0],
        (
            "#size(>2.5m)".to_string(),
            vec!["Size over 2.5 MB".to_string()]
        )
    );

    // Committed: the chip says the same, and no `size:>` plumbing survives.
    core.handle_intent(Intent::Complete);
    assert_eq!(
        tokens_and_tail(&mut core),
        (vec!["Size over 2.5 MB".to_string()], String::new())
    );
}

#[test]
fn an_age_reads_as_older_or_newer_than() {
    let directory = Directory::new("words-age");
    let mut core = core(&directory);
    type_in(&mut core, "#modified(<2w");
    assert_eq!(
        cards_with_meaning(&mut core)[0],
        (
            "#modified(<2w)".to_string(),
            vec!["Modified newer than 2 weeks".to_string()]
        )
    );
}

// Ranges, sets, negation, contradiction and order, over the real files
// Provider, walk and values Provider. Core composes them (§4.2); the files
// Provider reads the result off sizes and times the walk recorded.

/// What is shown, in the order it is shown.
fn ordered(core: &mut Core) -> Vec<String> {
    std::thread::sleep(Duration::from_millis(300));
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

#[test]
fn a_range_of_sizes_includes_both_ends_and_nothing_outside_them() {
    let directory = Directory::new("range");
    let mut core = core(&directory);
    type_in(&mut core, "#size(15kB..25kB) ");
    assert_eq!(shown(&mut core), ["big.bin"]);

    let mut wide = self::core(&directory);
    type_in(&mut wide, "#size(10b..20kB) ");
    assert_eq!(shown(&mut wide), ["big.bin", "small.txt"]);
}

#[test]
fn a_set_of_sizes_is_any_of_them() {
    let directory = Directory::new("set");
    let mut core = core(&directory);
    type_in(&mut core, "#size(3b,10b) ");
    assert_eq!(shown(&mut core), ["old.txt", "small.txt"]);
}

#[test]
fn a_bang_asks_for_everything_but() {
    let directory = Directory::new("not");
    let mut core = core(&directory);
    type_in(&mut core, "#size(!<10kB) ");
    assert_eq!(shown(&mut core), ["big.bin", "deep.bin"]);

    let mut apart = self::core(&directory);
    type_in(&mut apart, "#size(!10b..20kB) ");
    assert_eq!(shown(&mut apart), ["deep.bin", "old.txt"]);
}

#[test]
fn an_age_range_is_a_stretch_of_time() {
    let directory = Directory::new("age-range");
    let mut core = core(&directory);
    type_in(&mut core, "#modified(2w..6w) ");
    assert_eq!(shown(&mut core), ["old.txt"]);
}

#[test]
fn folders_and_files_asked_together_resolve_to_the_later_instead_of_an_empty_screen() {
    let directory = Directory::new("dir-file");
    let mut core = core(&directory);
    type_in(&mut core, "#dir #file ");
    // The listing, as `#file` alone has always been: what is here, not the tree.
    assert_eq!(shown(&mut core), ["big.bin", "old.txt", "small.txt"]);

    let mut other = self::core(&directory);
    type_in(&mut other, "#file #dir ");
    assert_eq!(shown(&mut other), ["folder"]);
}

#[test]
fn contradictory_sizes_resolve_to_the_later_one() {
    let directory = Directory::new("contradiction");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>1MB) #size(<1kB) ");
    assert_eq!(shown(&mut core), ["old.txt", "small.txt"]);
}

#[test]
fn an_order_ranks_the_whole_tree_not_just_the_first_names() {
    let directory = Directory::new("order");
    let mut core = core(&directory);
    type_in(&mut core, "#file #largest ");
    assert_eq!(
        ordered(&mut core),
        ["deep.bin", "big.bin", "small.txt", "old.txt"]
    );

    let mut smallest = self::core(&directory);
    type_in(&mut smallest, "#file #smallest ");
    assert_eq!(
        ordered(&mut smallest),
        ["old.txt", "small.txt", "big.bin", "deep.bin"]
    );

    let mut newest = self::core(&directory);
    type_in(&mut newest, "#file #newest ");
    assert_eq!(
        ordered(&mut newest).last().map(String::as_str),
        Some("old.txt"),
        "a month old is last when newest leads"
    );

    let mut oldest = self::core(&directory);
    type_in(&mut oldest, "#file #oldest ");
    assert_eq!(
        ordered(&mut oldest).first().map(String::as_str),
        Some("old.txt")
    );
}

#[test]
fn an_order_composes_with_a_filter() {
    let directory = Directory::new("order-filter");
    let mut core = core(&directory);
    type_in(&mut core, "#size(>5kB) #smallest ");
    assert_eq!(ordered(&mut core), ["big.bin", "deep.bin"]);
}
