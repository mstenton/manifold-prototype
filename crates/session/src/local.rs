//! A Core in this process, as a [`Session`](crate::Session).

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use manifold_core::{Core, Intent, IntentOutcome, Key, VisibilityReport};
use manifold_vocab::IntegratorEvent;

use crate::{Frame, Session};

pub struct LocalSession<'a> {
    core: &'a mut Core,
    shown: Frame,
    /// Events from Integrators, which arrive on their threads and are applied
    /// on this one: Core is never touched from two.
    events: Arc<Mutex<VecDeque<IntegratorEvent>>>,
    wake: Option<Receiver<()>>,
}

impl<'a> LocalSession<'a> {
    pub fn new(core: &'a mut Core) -> Self {
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let (signal, wake) = channel();
        if let Some(receiver) = core.take_event_receiver() {
            let queue = Arc::clone(&events);
            std::thread::spawn(move || {
                for event in receiver {
                    queue.lock().expect("event queue").push_back(event);
                    if signal.send(()).is_err() {
                        break;
                    }
                }
            });
        }
        let shown = take(core);
        Self {
            core,
            shown,
            events,
            wake: Some(wake),
        }
    }
}

impl Session for LocalSession<'_> {
    fn resolve_key(&mut self, key: Key) -> Option<Intent> {
        self.core.resolve_key(key)
    }

    fn handle_intent(&mut self, intent: Intent) -> IntentOutcome {
        self.core.handle_intent(intent)
    }

    fn frame(&mut self) -> &Frame {
        self.shown = take(self.core);
        &self.shown
    }

    fn buffer_is_empty(&self) -> bool {
        self.core.entry().buffer().is_empty()
    }

    fn cursor(&self) -> Option<&manifold_vocab::CardKey> {
        self.core.cursor().current()
    }

    fn report_visibility(&mut self, report: VisibilityReport) {
        self.core.report_visibility(report);
    }

    fn changed(&mut self) -> bool {
        let mut changed = self.core.run_due_live_reruns();
        loop {
            let event = self.events.lock().expect("event queue").pop_front();
            let Some(event) = event else { break };
            changed |= self.core.handle_event(event);
        }
        changed | self.core.run_due_live_reruns()
    }

    fn next_wakeup(&self) -> Option<Instant> {
        self.core.next_live_rerun()
    }

    fn waker(&mut self) -> Option<Receiver<()>> {
        self.wake.take()
    }
}

/// Renders, and takes what was rendered with where the Cursor is. `render`
/// borrows Core mutably, so the Cursor is read once that borrow has ended.
fn take(core: &mut Core) -> Frame {
    let mut frame = Frame::of(&core.render(), None);
    frame.cursor = core.cursor().current().cloned();
    frame
}
