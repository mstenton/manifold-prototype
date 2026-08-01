//! Wiring layer (§4). The only crate allowed to know every other crate
//! exists.

use manifold_core::Core;
use manifold_frontend::{EntryView, Frontend, PresentedCard};

/// This skeleton binary constructs nothing concrete; it needs some
/// Frontend to satisfy Core::new and never calls query(), so a no-op
/// stands in rather than pulling in a real Frontend crate here.
struct NullFrontend;

impl Frontend for NullFrontend {
    fn present(&self, _entry: EntryView<'_>, _cards: &[PresentedCard]) {}
}

fn main() {
    match Core::new(Vec::new(), Vec::new(), Vec::new(), Box::new(NullFrontend)) {
        Ok(_core) => {}
        Err(conflict) => {
            eprintln!("registration conflict at startup: {conflict:?}");
            std::process::exit(1);
        }
    }
}
