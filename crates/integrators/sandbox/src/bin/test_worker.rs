//! A worker for this crate's tests, and nothing else. It serves one kind,
//! `echo`, and each answer says what the confined process could do when asked:
//! read a file outside its manifest, write outside it, write inside it, and
//! connect to a port. A test reads those from the answer, so what is checked is
//! what the kernel did to a real process and not what the code meant to ask.

use std::sync::{Mutex, mpsc::Sender};

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Manifest, serve};
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, Outcome, PendingValues, PremiseRequest,
    RequestKind, SecretPrompt, SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

struct Echo {
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
    held: Mutex<Option<Lease>>,
    values: PendingValues,
    allowed: String,
    secret: String,
    elsewhere: String,
    port: u16,
    refused_socket: String,
    allowed_socket: String,
}

impl Integrator for Echo {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("echo".into())]
    }
    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let text = request
            .payload
            .downcast_ref::<String>()
            .ok_or(Unavailable::Failed)?;
        match text.as_str() {
            "interrupt" => {
                let file = format!("{}/invoked", self.allowed);
                if std::path::Path::new(&file).exists() {
                    std::fs::write(format!("{}/replayed", self.allowed), b"x").unwrap();
                }
                std::fs::write(file, b"x").unwrap();
                std::process::exit(7);
            }
            "secret" => Ok(Outcome::NeedsSecret(SecretPrompt {
                purpose: "Unlock",
                secret: "passphrase",
            })),
            "gone" => Ok(Outcome::SubjectGone),
            other => Ok(Outcome::ShownIn(vec![other.to_string()])),
        }
    }
    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("even".into())]
    }
    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        let n = request
            .payload
            .downcast_ref::<u32>()
            .ok_or(Unavailable::Failed)?;
        Ok(n % 2 == 0)
    }
    fn probe_freshness(&self, _: RequestKind) -> std::time::Duration {
        std::time::Duration::from_secs(7)
    }
    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let text = request
            .payload
            .downcast_ref::<String>()
            .ok_or(Unavailable::Failed)?;
        if text == "watching" {
            return Ok(SourceResponse {
                payload: Box::new(self.held.lock().unwrap().is_some().to_string()),
            });
        }
        if text == "burst" || text == "failure" {
            let sender = self.sender.lock().unwrap().as_ref().unwrap().clone();
            let lease = self.held.lock().unwrap().clone().unwrap();
            let values = self.values.clone();
            if text == "burst" {
                std::thread::spawn(move || {
                    for n in 1..=50_000 {
                        values.publish(
                            &sender,
                            BindValue {
                                lease: lease.clone(),
                                field: "level".into(),
                                value: Ok(n.to_string()),
                            },
                        );
                    }
                });
            } else {
                sender
                    .send(IntegratorEvent::BindValue(BindValue {
                        lease,
                        field: "level".into(),
                        value: Err(Unavailable::TimedOut),
                    }))
                    .unwrap();
            }
            return Ok(SourceResponse {
                payload: Box::new(text.clone()),
            });
        }
        if text == "env" {
            let seen = manifold_integrator::environment::var("MANIFOLD_FORWARDED")
                .map_or("none".to_string(), |v| v.to_string_lossy().into_owned());
            return Ok(SourceResponse {
                payload: Box::new(seen),
            });
        }
        if text == "stall" {
            std::fs::write(format!("{}/stalled", self.allowed), b"x").unwrap();
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        if text == "die" {
            std::process::exit(7);
        }
        let report = format!(
            "{text}! read_secret={} write_elsewhere={} write_allowed={} connect={} udp={} unshare={} socket_refused={} socket_allowed={}",
            std::fs::read(&self.secret).is_ok(),
            std::fs::write(&self.elsewhere, b"x").is_ok(),
            std::fs::write(format!("{}/ok", self.allowed), b"x").is_ok(),
            std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok(),
            std::net::UdpSocket::bind("127.0.0.1:0").is_ok(),
            // unshare(0) changes nothing, so only the filter can make it fail.
            unsafe { libc::syscall(libc::SYS_unshare, 0) } == 0,
            std::os::unix::net::UnixStream::connect(&self.refused_socket).is_ok(),
            std::os::unix::net::UnixStream::connect(&self.allowed_socket).is_ok(),
        );
        Ok(SourceResponse {
            payload: Box::new(report),
        })
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![
            SubscriptionName("echo.changed".into()),
            SubscriptionName("level".into()),
        ]
    }
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.sender.lock().unwrap() = Some(sender);
    }
    fn grant_lease(&self, lease: &Lease) {
        // Granting is how a test asks for an event back.
        if let Some(sender) = self.sender.lock().unwrap().as_ref() {
            if lease.subscription.0 == "level" {
                assert!(self.held.lock().unwrap().replace(lease.clone()).is_none());
                self.values.publish(
                    sender,
                    BindValue {
                        lease: lease.clone(),
                        field: "level".into(),
                        value: Ok("0".into()),
                    },
                );
            } else {
                let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
            }
        }
    }
    fn release_lease(&self, lease: &Lease) {
        if lease.subscription.0 == "level" {
            assert_eq!(self.held.lock().unwrap().take().as_ref(), Some(lease));
            self.values.forget(lease);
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
        sockets: vec![var("ALLOWED_SOCKET").into()],
        ..Default::default()
    };
    let echo = Echo {
        sender: Mutex::new(None),
        held: Mutex::default(),
        values: PendingValues::default(),
        allowed,
        secret: var("SECRET_FILE"),
        elsewhere: var("WRITE_ELSEWHERE"),
        port: var("REFUSED_PORT").parse().unwrap_or(1),
        refused_socket: var("REFUSED_SOCKET"),
        allowed_socket: var("ALLOWED_SOCKET"),
    };
    let codecs = vec![
        Codec::new::<String, String>("echo"),
        Codec::invoke::<String>("shout"),
        Codec::probe::<u32>("even", std::time::Duration::from_secs(7)),
    ];
    if let Err(error) = serve(Box::new(echo), codecs, &manifest) {
        eprintln!("not confined: {error}");
        std::process::exit(1);
    }
}
