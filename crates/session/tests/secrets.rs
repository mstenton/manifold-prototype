//! A secret is typed, masked by Core before it is ever presented, and so never
//! leaves the daemon in a frame (§11.3). The test reads the raw bytes the
//! daemon sends, not the decoded frame, so it cannot be fooled by a field the
//! decoder ignores.

use std::io::{BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::channel;

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_session::server::{Host, serve};
use manifold_session::{Hello, Reply, Request, VERSION, socket, wire};
use manifold_vocab::{
    Action, ActionId, Argument, Disposition, Exposure, InvocationRequest, Item, ItemId, ModifierId,
    Outcome, Performer, PresentationHints, RequestKind, SecretPrompt, Unavailable,
};

const SECRET: &str = "hunter2-correct-horse";

struct Notes;
impl Provider for Notes {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("note"),
                kind: "Note".into(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".into(),
                presentation_hints: PresentationHints {
                    primary: "old".into(),
                    ..Default::default()
                },
            }],
            reason: None,
        }
    }
}

struct Open;
impl Adapter for Open {
    fn actions(&self, _: &[Item]) -> Vec<Action> {
        vec![Action {
            id: ActionId::from_str("open"),
            label: "Unlock".into(),
            glyph: "u".into(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }
    fn invoke(
        &self,
        _: &ActionId,
        _: &[Item],
        argument: Option<Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let secret = match argument {
            Some(Argument::Secret(secret)) => Some(secret.to_string()),
            _ => None,
        };
        vec![InvocationRequest {
            kind: RequestKind("lock".into()),
            payload: Box::new(secret),
        }]
    }
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Note".into(), ActionId::from_str("open"))]
    }
}

struct Lock;
impl Integrator for Lock {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("lock".into())]
    }
    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        match request.payload.downcast_ref::<Option<String>>().unwrap() {
            None => Ok(Outcome::NeedsSecret(SecretPrompt {
                purpose: "Unlock the notes",
                secret: "Passphrase",
            })),
            Some(_) => Err(Unavailable::Failed),
        }
    }
}

struct One(Option<Core>);
impl Host for One {
    fn open(&mut self, _: &Hello) -> Result<&mut Core, String> {
        Ok(self.0.get_or_insert_with(|| {
            Core::new(
                vec![Box::new(Notes)],
                vec![Box::new(Open)],
                vec![Box::new(Lock)],
            )
            .unwrap()
        }))
    }
    fn begin(&mut self, _: &Hello) {}
    fn core(&mut self, _: &manifold_session::SessionKey) -> Option<&mut Core> {
        self.0.as_mut()
    }
}

/// Everything the daemon says, as the bytes it said them, until a pause.
fn drain(from: &mut BufReader<UnixStream>, count: usize) -> Vec<u8> {
    let mut said = Vec::new();
    for _ in 0..count {
        let reply: Reply = wire::read(from).unwrap().unwrap();
        wire::write(&mut said, &reply).unwrap();
    }
    said
}

#[test]
fn a_secret_that_was_typed_is_in_no_byte_the_daemon_sent() {
    let dir = std::env::temp_dir().join(format!("manifold-secrets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("manifold/daemon.sock");
    let listener = socket::listen(&path).unwrap();
    let (stop, stopped) = channel();
    let server = std::thread::spawn(move || serve(listener, &mut One(None), &stopped).unwrap());

    let mut stream = UnixStream::connect(&path).unwrap();
    let mut from = BufReader::new(stream.try_clone().unwrap());
    let mut said = Vec::new();
    wire::write(
        &mut stream,
        &Request::Hello(Hello {
            version: VERSION,
            ..Hello::default()
        }),
    )
    .unwrap();
    said.extend(drain(&mut from, 1));
    // Activate asks for the passphrase; then it is typed, character by character.
    wire::write(&mut stream, &Request::Intent(Intent::Activate)).unwrap();
    said.extend(drain(&mut from, 1));
    for character in SECRET.chars() {
        wire::write(&mut stream, &Request::Intent(Intent::Insert(character))).unwrap();
        said.extend(drain(&mut from, 1));
        wire::write(&mut stream, &Request::Render).unwrap();
        said.extend(drain(&mut from, 1));
    }
    stream.flush().unwrap();

    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("Passphrase"), "the prompt was reached");
    assert!(
        said.contains(&"\u{2022}".repeat(SECRET.len())),
        "and shown as dots"
    );
    for window in [SECRET, &SECRET[..6], &SECRET[SECRET.len() - 6..]] {
        assert!(!said.contains(window), "a piece of the secret was sent");
    }
    let _ = stop.send(());
    drop(stream);
    let _ = server.join();
    let _ = std::fs::remove_dir_all(&dir);
}
