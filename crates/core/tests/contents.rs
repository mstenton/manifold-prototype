//! Searching inside files: the files Provider asks, the filesystem Integrator
//! reads, and the card says what matched (§10.2).

use std::fs;

use manifold_adapter_file::FileAdapter;
use manifold_core::Core;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_provider_files::FilesProvider;

#[test]
fn a_file_found_by_its_contents_shows_the_line_that_matched() {
    let root = std::env::temp_dir().join(format!("manifold-contents-{}", std::process::id()));
    fs::create_dir_all(root.join(".hidden")).unwrap();
    fs::write(root.join("notes.org"), "first\n* Buy a Zeppelin soon\n").unwrap();
    fs::write(root.join(".hidden/secret.txt"), "zeppelin\n").unwrap();
    fs::write(root.join("picture.bin"), "zeppelin\n").unwrap();
    let mut core = Core::new(
        vec![Box::new(FilesProvider::from_dir(&root).unwrap())],
        vec![Box::new(FileAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .unwrap();

    let found = core.set_buffer("zeppelin");

    assert_eq!(found.cards.len(), 1);
    assert_eq!(found.cards[0].spec.primary, "notes.org");
    assert_eq!(found.cards[0].spec.supporting, ["2: * Buy a Zeppelin soon"]);
    fs::remove_dir_all(root).unwrap();
}
