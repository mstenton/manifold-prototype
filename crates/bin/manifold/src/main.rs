//! Wiring layer (§4). The only crate allowed to know every other crate
//! exists.

use manifold_core::Core;

fn main() {
    match Core::new(Vec::new(), Vec::new(), Vec::new()) {
        Ok(_core) => {}
        Err(conflict) => {
            eprintln!("registration conflict at startup: {conflict:?}");
            std::process::exit(1);
        }
    }
}
