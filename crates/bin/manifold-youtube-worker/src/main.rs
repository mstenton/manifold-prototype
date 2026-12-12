//! The YouTube Integrator in its own confined process (§4, §15). Started by the
//! daemon, which speaks to it on standard input and output; it is not run by
//! hand. If the process cannot be confined it says nothing and exits, and the
//! daemon runs without it.

fn main() {
    let pictures = manifold_integrator_youtube::picture_directory();
    // The last thing done with the filesystem as it is.
    if let Err(error) = std::fs::create_dir_all(&pictures) {
        eprintln!("manifold-youtube-worker: {}: {error}", pictures.display());
        std::process::exit(1);
    }
    let Some(manifest) = manifold_integrator_youtube::manifest() else {
        eprintln!("manifold-youtube-worker: no proxy was given");
        std::process::exit(1);
    };
    let result = manifold_integrator_sandbox::serve(
        Box::new(manifold_integrator_youtube::YoutubeIntegrator::default()),
        manifold_integrator_youtube::codecs(),
        &manifest,
    );
    if let Err(error) = result {
        eprintln!("manifold-youtube-worker: not confined: {error}");
        std::process::exit(1);
    }
}
