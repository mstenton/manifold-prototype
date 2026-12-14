//! §6.2. One queued notification for a set of replaceable bound values.
//! A clone refers to the same pending delivery, never a second snapshot.
use crate::{BindValue, IntegratorEvent, Lease};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, mpsc::Sender},
};

#[derive(Default, Debug)]
struct Batch {
    queued: bool,
    values: BTreeMap<(Lease, String), BindValue>,
}

#[derive(Default, Debug, Clone)]
pub struct PendingValues(Arc<Mutex<Batch>>);

impl PartialEq for PendingValues {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PendingValues {}

impl PendingValues {
    /// Queue once until the consumer drains the batch. Producers use a
    /// finite set of fields on held leases and forget each lease on release.
    pub fn publish(&self, sender: &Sender<IntegratorEvent>, value: BindValue) {
        let mut batch = self.0.lock().unwrap();
        batch
            .values
            .insert((value.lease.clone(), value.field.clone()), value);
        if !batch.queued {
            batch.queued = sender.send(IntegratorEvent::Latest(self.clone())).is_ok();
        }
    }

    pub fn forget(&self, lease: &Lease) {
        self.0.lock().unwrap().values.retain(|(l, _), _| l != lease);
    }

    pub fn drain(&self) -> impl Iterator<Item = BindValue> + use<> {
        let mut batch = self.0.lock().unwrap();
        batch.queued = false;
        std::mem::take(&mut batch.values).into_values()
    }
}
