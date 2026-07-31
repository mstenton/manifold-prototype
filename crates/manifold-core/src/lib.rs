//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use manifold_adapter::Adapter;
use manifold_provider::Provider;

pub struct Core {
    providers: Vec<Box<dyn Provider>>,
    adapters: Vec<Box<dyn Adapter>>,
}

impl Core {
    pub fn new(providers: Vec<Box<dyn Provider>>, adapters: Vec<Box<dyn Adapter>>) -> Self {
        Self {
            providers,
            adapters,
        }
    }
}
