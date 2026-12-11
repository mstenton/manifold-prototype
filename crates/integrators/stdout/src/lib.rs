//! Answering whoever started this process (§7.2): the chosen lines go to its
//! standard output. That descriptor is the process's own, not another
//! program's, so this holds no connection (§5.1). It is an Integrator because
//! only Integrators perform requests (§4.2).

use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use manifold_integrator::Integrator;
use manifold_protocols::{CHOOSE_REQUEST, ChooseRequest};
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

pub struct StdoutIntegrator {
    out: Mutex<Box<dyn Write + Send>>,
    /// Set once an answer is written. Whoever built both this and the
    /// Frontend reads it after the session ends, to choose an exit status:
    /// Core never learns that exit statuses exist, and an Integrator cannot
    /// reach Core (§4.2), so the one place that knows both ends carries it.
    chosen: Arc<AtomicBool>,
}

impl StdoutIntegrator {
    pub fn new(chosen: Arc<AtomicBool>) -> Self {
        Self::to_writer(std::io::stdout(), chosen)
    }

    /// Any writer, so the answer can be read back without a process.
    pub fn to_writer(out: impl Write + Send + 'static, chosen: Arc<AtomicBool>) -> Self {
        Self {
            out: Mutex::new(Box::new(out)),
            chosen,
        }
    }
}

impl Integrator for StdoutIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind(CHOOSE_REQUEST.into())]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let chosen = request
            .payload
            .downcast_ref::<ChooseRequest>()
            .ok_or(Unavailable::Failed)?;
        let mut answer = String::new();
        for line in &chosen.lines {
            answer.push_str(line);
            answer.push('\n');
        }
        let mut out = self.out.lock().map_err(|_| Unavailable::Failed)?;
        // Flushed here, not left to a drop: the process exits without
        // dropping anything (§1.2), and a buffered answer would be lost.
        out.write_all(answer.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|_| Unavailable::Failed)?;
        self.chosen.store(true, Ordering::SeqCst);
        Ok(Outcome::Succeeded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    /// A writer whose contents the test can read after the Integrator owns it.
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn choose(lines: &[&str]) -> InvocationRequest {
        InvocationRequest {
            kind: RequestKind(CHOOSE_REQUEST.into()),
            payload: Box::new(ChooseRequest {
                lines: lines.iter().map(|line| line.to_string()).collect(),
            }),
        }
    }

    #[test]
    fn lines_are_written_one_each_and_a_choice_is_recorded() {
        let written = Shared::default();
        let chosen = Arc::new(AtomicBool::new(false));
        let integrator = StdoutIntegrator::to_writer(written.clone(), chosen.clone());
        assert_eq!(
            integrator.invoke(&choose(&["a", "b"])),
            Ok(Outcome::Succeeded)
        );
        assert_eq!(*written.0.lock().unwrap(), b"a\nb\n");
        assert!(chosen.load(Ordering::SeqCst));
    }

    #[test]
    fn a_closed_pipe_is_a_failure_and_no_choice() {
        let chosen = Arc::new(AtomicBool::new(false));
        let integrator = StdoutIntegrator::to_writer(Closed, chosen.clone());
        assert_eq!(integrator.invoke(&choose(&["a"])), Err(Unavailable::Failed));
        assert!(!chosen.load(Ordering::SeqCst));
    }

    #[test]
    fn a_payload_that_is_not_a_choice_is_a_failure() {
        let chosen = Arc::new(AtomicBool::new(false));
        let integrator = StdoutIntegrator::to_writer(Shared::default(), chosen);
        let wrong = InvocationRequest {
            kind: RequestKind(CHOOSE_REQUEST.into()),
            payload: Box::new(7_u32),
        };
        assert_eq!(integrator.invoke(&wrong), Err(Unavailable::Failed));
    }
}
