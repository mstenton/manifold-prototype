//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use manifold_adapter::Adapter;
use manifold_provider::Provider;
use manifold_vocab::Registry;

pub struct Core {
    providers: Vec<Box<dyn Provider>>,
    adapters: Vec<Box<dyn Adapter>>,
    /// Core holds the registry and owns nothing in it (§3.2) — this field
    /// stores contracts registered by Providers and Adapters, and Core
    /// never inspects what any of them mean.
    registry: Registry,
}

impl Core {
    pub fn new(providers: Vec<Box<dyn Provider>>, adapters: Vec<Box<dyn Adapter>>) -> Self {
        Self {
            providers,
            adapters,
            registry: Registry::new(),
        }
    }
}
