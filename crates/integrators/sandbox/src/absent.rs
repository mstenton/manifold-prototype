//! What stands where a worker could not be started.

use manifold_integrator::Integrator;
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, SubscriptionName,
    Unavailable,
};

/// Serves the same kinds and subscriptions as the Integrator it stands in for,
/// and answers every request that it failed. Providers declare what they read
/// and Core refuses to start with a declaration nothing serves, so a worker
/// that will not start cannot simply be left out: the Provider is told it is
/// unavailable instead (§11.5). It does no work, so it is not a fallback.
pub struct Absent {
    kinds: Vec<String>,
    subscriptions: Vec<String>,
}

impl Absent {
    pub fn new(kinds: &[&str], subscriptions: &[&str]) -> Self {
        Self {
            kinds: kinds.iter().map(|s| s.to_string()).collect(),
            subscriptions: subscriptions.iter().map(|s| s.to_string()).collect(),
        }
    }
}

impl Integrator for Absent {
    fn serves(&self) -> Vec<RequestKind> {
        self.kinds.iter().cloned().map(RequestKind).collect()
    }
    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
    fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        Err(Unavailable::Failed)
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        self.subscriptions
            .iter()
            .cloned()
            .map(SubscriptionName)
            .collect()
    }
}
