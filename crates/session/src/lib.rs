//! The conversation between a Frontend and a Core that is not in its process
//! (§4, §9.1). A Frontend sends what the user did and what is visible; Core
//! answers with what to show. Nothing else crosses.

use manifold_core::{Intent, IntentOutcome, Presentation, VisibilityReport};
use manifold_vocab::{
    CardKey, CommittedToken, PresentedCard, PresentedHint, PresentedPanel, PresentedSection,
};
use serde::{Deserialize, Serialize};

/// What a Frontend is shown, owned, so it can cross a socket and be kept. It is
/// `Presentation` with the borrows taken, and the Cursor beside it: the loop
/// reads that between frames and must not have to ask for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub tokens: Vec<CommittedToken>,
    pub pinned: usize,
    pub tail: String,
    /// Where the caret is in `tail`, in bytes of UTF-8 and always between two
    /// characters. A Frontend whose strings count otherwise converts.
    pub text_cursor: usize,
    pub ghost: Option<String>,
    pub placeholder: Option<String>,
    pub busy: Option<String>,
    pub panel: Option<PresentedPanel>,
    pub cards: Vec<PresentedCard>,
    pub sections: Vec<PresentedSection>,
    pub hints: Vec<PresentedHint>,
    pub cursor: Option<CardKey>,
}

impl Frame {
    /// Takes `presentation` and where the Cursor is.
    pub fn of(presentation: &Presentation<'_>, cursor: Option<&CardKey>) -> Self {
        let entry = &presentation.entry;
        Self {
            tokens: entry.tokens.to_vec(),
            pinned: entry.pinned,
            tail: entry.tail.to_string(),
            text_cursor: entry.text_cursor,
            ghost: entry.ghost.map(str::to_string),
            placeholder: entry.placeholder.map(str::to_string),
            busy: entry.busy.map(str::to_string),
            panel: presentation.panel.cloned(),
            cards: presentation.cards.to_vec(),
            sections: presentation.sections.to_vec(),
            hints: presentation.hints.to_vec(),
            cursor: cursor.cloned(),
        }
    }
}

/// The environment a launcher was started in, as bytes: a Linux variable is not
/// text. Its `Debug` says how many there are and nothing else, because values
/// are where tokens live and a `{:?}` of a `Hello` in a log must not carry them.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment(pub Vec<(Vec<u8>, Vec<u8>)>);

impl std::fmt::Debug for Environment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Environment({} variables)", self.0.len())
    }
}

impl Environment {
    /// This process's own environment.
    pub fn of_this_process() -> Self {
        use std::os::unix::ffi::OsStrExt;
        Self(
            std::env::vars_os()
                .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
                .collect(),
        )
    }

    pub fn into_os(self) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
        use std::os::unix::ffi::OsStringExt;
        self.0
            .into_iter()
            .map(|(k, v)| {
                (
                    std::ffi::OsString::from_vec(k),
                    std::ffi::OsString::from_vec(v),
                )
            })
            .collect()
    }
}

/// What a surface is for, which decides what it may take the place of. A newer
/// session replaces an older one of the same role and no other: pressing the
/// launcher key again closes the launcher, and does not close the toasts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// A window the user asked for and types into.
    #[default]
    Launcher,
    /// A surface that stays up, takes no input, and shows what arrives.
    Toasts,
    /// A surface that stays up, takes no input, and shows what the user has
    /// pinned (§9.1). Its own role, so it neither replaces the toasts nor is
    /// replaced by the launcher.
    Pinned,
    /// The bar's lines from a saved query: its own role, so listing it takes
    /// nobody's screen.
    Standing,
}

/// Which Core a session is on: the Providers it asked for, and its role. A
/// surface that stays up does not share a Core with one the user types into,
/// since they would share an Entry and a Cursor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionKey {
    pub providers: Option<String>,
    pub role: Role,
}

/// How a session is to begin. Everything a launcher's environment used to say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    pub role: Role,
    /// The Providers asked for, comma separated; none is the default session.
    pub providers: Option<String>,
    /// An expression committed before the first frame (`#running`).
    pub start: Option<String>,
    /// Whether the session is about the window it was invoked from (§8.3).
    pub attach: bool,
    /// Benchmark-only text to have typed already.
    pub initial_query: Option<String>,
    /// What programs started for this session are started in (§15). None means
    /// the daemon's own, which is only right for something that is not a person
    /// at a key binding.
    pub environment: Option<Environment>,
}

/// A way of opening a session, as a Frontend is told of it (§14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    /// The one character that chooses it from a bar, if any does.
    pub key: Option<String>,
    /// Comma separated; empty is the default session.
    pub providers: String,
    pub start: String,
    /// Begin one result down.
    pub step: bool,
    /// Say Hello with `attach` (§8.3).
    pub attach: bool,
    /// Its first lines stand in the bar.
    pub bar: bool,
}

/// What a Frontend says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Surface(surface::Call),
    Hello(Hello),
    Intent(Intent),
    /// What a key means now. It is a question and not a table the Frontend
    /// holds, because suggested bindings are assigned per Layer (§9.5): the
    /// same key means different things on different screens.
    Resolve(manifold_vocab::Key),
    /// The current frame, without changing anything.
    Render,
    Visibility(VisibilityReport),
    /// The ways in that have names.
    Presets,
}

/// What Core says back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Surface(serde_json::Value),
    /// The answer to a `Resolve`.
    Resolved(Option<Intent>),
    /// The session has begun, and this is its first frame.
    Welcome(Frame),
    /// An `Intent` was applied. No frame: a Frontend applies the keys that are
    /// waiting and then asks for one, so that edits behind a slow frame are not
    /// each searched for. What the loop reads between those keys comes back
    /// here instead: whether the session ended, whether the text is now empty
    /// (a held Backspace must stop at a chip, so it needs the answer after each
    /// key, not after the last frame), and where the Cursor is.
    Ack {
        exited: bool,
        buffer_empty: bool,
        cursor: Option<CardKey>,
    },
    /// The answer to a `Render`.
    Frame(Frame),
    /// Sent unasked: something live changed, so a frame is owed. It carries no
    /// frame, so the one asked for is never older than the change.
    Changed,
    /// The request was not honoured, and why.
    Refused(String),
    Presets(Vec<Preset>),
}

mod client;
mod local;
pub mod server;
pub mod socket;
pub mod surface;
pub mod wire;
pub use client::{Connect, RemoteSession};
pub use local::LocalSession;

/// The protocol's version. A client and a daemon of different versions do not
/// talk: they are refused with that said, never guessed at.
pub const VERSION: u32 = 1;

/// What a Frontend's loop needs of a Core, wherever it is. Two answers: a
/// `LocalSession` is a Core in this process, as every test has; a remote one is
/// a Core in the daemon, reached over a socket.
///
/// The shape follows the loop and not Core: the loop applies the keys that are
/// waiting and then draws once, so applying and showing are separate calls; and
/// it must learn of changes nobody asked for (a player's value, a picture that
/// landed) without polling a Core it may not hold, so those arrive as a wake-up
/// and `changed`.
pub trait Session {
    /// What a key means now (§9.5). Not a fixed table: suggested bindings
    /// follow the Layer, so a remote session asks.
    fn resolve_key(&mut self, key: manifold_core::Key) -> Option<Intent>;

    /// Applies one intent and says whether it ended the session. Nothing is
    /// shown yet.
    fn handle_intent(&mut self, intent: Intent) -> IntentOutcome;

    /// What to show now.
    fn frame(&mut self) -> &Frame;

    /// Whether the text being typed is empty *now*, counting every intent
    /// applied since the last frame.
    fn buffer_is_empty(&self) -> bool;

    /// The card the Cursor is on *now*, on the same terms.
    fn cursor(&self) -> Option<&CardKey>;

    /// Tells Core which cards are on screen. It never renders (§9.1).
    fn report_visibility(&mut self, report: VisibilityReport);

    /// Whether something changed that nobody asked for, so a frame is owed:
    /// a live re-run came due, or an Integrator said a value moved.
    fn changed(&mut self) -> bool;

    /// When this session next needs the loop to wake on its own account, if it
    /// runs timers itself. A remote one does not: it is woken by what arrives.
    fn next_wakeup(&self) -> Option<std::time::Instant>;

    /// Whether the session is over because the Core cannot be reached, as
    /// distinct from the person leaving. A Frontend closes when it is.
    fn ended(&self) -> bool {
        false
    }

    /// A signal that something has arrived and `changed` should be asked. Taken
    /// once, to be forwarded into the loop's own sources.
    fn waker(&mut self) -> Option<std::sync::mpsc::Receiver<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_core::Core;
    use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
    use manifold_vocab::{
        CardVisual, Facet, FacetContract, Item, ItemId, Meaning, Modifier, ModifierId,
        PresentationHints, Registrations, ScopeName, VisualProminence,
    };
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;

    /// Items with everything a card can hold: a picture at a path that is not
    /// text, details, a trailing note, and a Modifier to commit.
    struct Gallery;

    impl Provider for Gallery {
        fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
            Some(self)
        }
        fn registrations(&self) -> Registrations {
            Registrations {
                facets: vec![(Facet("pic".into()), FacetContract::None)],
                scope: Some(ScopeName("gallery".into())),
                ..Registrations::default()
            }
        }
        fn search(&self, query: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
            SearchResult {
                items: ["één", "tvåhundra", "三"]
                    .into_iter()
                    .filter(|name| name.contains(query))
                    .map(|name| Item {
                        identity: ItemId::from_str(name),
                        kind: "Picture".into(),
                        facets: [Facet("pic".into())].into(),
                        attributes: Default::default(),
                        provenance: "gallery".into(),
                        presentation_hints: PresentationHints {
                            primary: name.into(),
                            glyph: "\u{f03e}".into(),
                            trailing: vec!["2y ago".into()],
                            supporting: vec!["a line".into(), "another".into()],
                            visual: Some(CardVisual {
                                // Not UTF-8: 0xff can never begin a character.
                                image: PathBuf::from(std::ffi::OsStr::from_bytes(
                                    b"/p/\xff\xfe.png",
                                )),
                                prominence: VisualProminence::Prominent,
                                badge: None,
                            }),
                            ..Default::default()
                        },
                    })
                    .collect(),
                reason: None,
            }
        }
    }

    impl manifold_provider::Completes for Gallery {
        fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
            let pic = Modifier::new(ModifierId::from_str("gallery:pic"), "#pic", "#").meaning(
                Meaning::Facet {
                    facet: Facet("pic".into()),
                    present: true,
                },
            );
            "pic"
                .starts_with(partial)
                .then_some(SigilCandidate::Modifier(pic))
                .into_iter()
                .collect()
        }
    }

    fn core() -> Core {
        Core::new(vec![Box::new(Gallery)], Vec::new(), Vec::new()).unwrap()
    }

    fn frame(core: &mut Core) -> Frame {
        let presentation = core.render();
        let cursor = None;
        Frame::of(&presentation, cursor)
    }

    fn round_trip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(
        value: &T,
    ) {
        let text = serde_json::to_string(value).expect("it serialises");
        assert!(!text.contains('\n'), "a message is one line");
        let back: T = serde_json::from_str(&text).expect("it reads back");
        assert_eq!(&back, value);
    }

    #[test]
    fn a_real_frame_survives_the_wire_unchanged() {
        let mut core = core();
        for character in "#pic ".chars() {
            core.handle_intent(Intent::Insert(character));
            core.render();
        }
        let shown = frame(&mut core);
        assert!(
            !shown.cards.is_empty() && !shown.tokens.is_empty(),
            "the frame has something"
        );
        round_trip(&shown);
        round_trip(&Reply::Welcome(shown.clone()));
        round_trip(&Reply::Frame(shown.clone()));
        round_trip(&Reply::Ack {
            exited: true,
            buffer_empty: false,
            cursor: Some(CardKey::Item(ItemId::from_str("x"))),
        });
        round_trip(&Reply::Changed);
    }

    #[test]
    fn a_picture_at_a_path_that_is_not_text_arrives_as_the_same_bytes() {
        let mut core = core();
        let shown = frame(&mut core);
        let sent = &shown.cards[0].spec.visual.as_ref().unwrap().image;
        assert_eq!(sent.as_os_str().as_bytes(), b"/p/\xff\xfe.png");
        let back: Frame = serde_json::from_str(&serde_json::to_string(&shown).unwrap()).unwrap();
        assert_eq!(
            back.cards[0]
                .spec
                .visual
                .as_ref()
                .unwrap()
                .image
                .as_os_str()
                .as_bytes(),
            b"/p/\xff\xfe.png"
        );
    }

    #[test]
    fn what_is_said_to_core_survives_the_wire() {
        use manifold_vocab::{ItemId, Key, KeyCode, Modifiers};
        round_trip(&Request::Hello(Hello {
            version: 1,
            role: Role::Toasts,
            providers: Some("apps,files".into()),
            start: Some("#running".into()),
            attach: true,
            initial_query: None,
            environment: Some(Environment(vec![(b"A".to_vec(), vec![0xff, b'z'])])),
        }));
        assert_eq!(
            format!(
                "{:?}",
                Environment(vec![(b"TOKEN".to_vec(), b"hunter2".to_vec())])
            ),
            "Environment(1 variables)"
        );
        round_trip(&Request::Render);
        for intent in [
            Intent::Insert('é'),
            Intent::Insert('三'),
            Intent::DeleteBackward,
            Intent::Activate,
            Intent::CursorDown,
            Intent::Complete,
            Intent::PointAt(CardKey::Item(ItemId::from_str("één"))),
        ] {
            round_trip(&Request::Intent(intent));
        }
        let _ = (Key {
            code: KeyCode::Char('a'),
            modifiers: Modifiers::default(),
        },);
        round_trip(&Request::Visibility(VisibilityReport {
            cards: [CardKey::Item(ItemId::from_str("x"))].into(),
            context_panel: true,
        }));
        round_trip(&Reply::Refused("version 2 is not version 1".into()));
    }

    #[test]
    fn a_frame_for_an_empty_session_is_small() {
        let mut core = core();
        let empty = Frame::of(&core.render(), None);
        assert!(serde_json::to_string(&empty).unwrap().len() < 4_000);
    }
}
