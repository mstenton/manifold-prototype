//! A worker for this crate's tests, and nothing else. It serves one kind,
//! `echo`, and each answer says what the confined process could do when asked:
//! read a file outside its manifest, write outside it, write inside it, and
//! connect to a port. A test reads those from the answer, so what is checked is
//! what the kernel did to a real process and not what the code meant to ask.

use std::sync::{Mutex, mpsc::Sender};

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Manifest, serve};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

struct Echo {
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
    allowed: String,
    secret: String,
    elsewhere: String,
    port: u16,
}

impl Integrator for Echo {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("echo".into())]
    }
    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let text = request
            .payload
            .downcast_ref::<String>()
            .ok_or(Unavailable::Failed)?;
        let report = format!(
            "{text}! read_secret={} write_elsewhere={} write_allowed={} connect={}",
            std::fs::read(&self.secret).is_ok(),
            std::fs::write(&self.elsewhere, b"x").is_ok(),
            std::fs::write(format!("{}/ok", self.allowed), b"x").is_ok(),
            std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok(),
        );
        Ok(SourceResponse {
            payload: Box::new(report),
        })
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("echo.changed".into())]
    }
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.sender.lock().unwrap() = Some(sender);
    }
    fn grant_lease(&self, lease: &Lease) {
        // Granting is how a test asks for an event back.
        if let Some(sender) = self.sender.lock().unwrap().as_ref() {
            let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
        }
    }
}

fn main() {
    let var = |name| std::env::var(name).unwrap_or_default();
    let allowed = var("ALLOWED_DIR");
    let manifest = Manifest {
        read: vec![
            "/usr".into(),
            "/lib".into(),
            "/lib64".into(),
            allowed.clone().into(),
        ],
        write: vec![allowed.clone().into()],
        connect: vec![],
    };
    let echo = Echo {
        sender: Mutex::new(None),
        allowed,
        secret: var("SECRET_FILE"),
        elsewhere: var("WRITE_ELSEWHERE"),
        port: var("REFUSED_PORT").parse().unwrap_or(1),
    };
    let codecs = vec![Codec::new::<String, String>("echo")];
    if let Err(error) = serve(Box::new(echo), codecs, &manifest) {
        eprintln!("not confined: {error}");
        std::process::exit(1);
    }
}
