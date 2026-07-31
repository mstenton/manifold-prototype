//! Wiring layer (§4). The only crate allowed to know every other crate
//! exists.

use manifold_core::Core;

fn main() {
    let _core = Core::new(Vec::new(), Vec::new());
}
