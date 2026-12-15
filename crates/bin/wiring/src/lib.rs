//! The one assembly of roles the interactive binaries share (§4): which
//! Providers, Adapters and Integrators exist. Wiring only; it decides nothing
//! any of them does.

use std::{os::unix::fs::FileTypeExt, path::PathBuf};

use manifold_adapter::Adapter;
use manifold_adapter_application::ApplicationAdapter;
use manifold_adapter_choice::ChoiceAdapter;
use manifold_adapter_clipping::ClippingAdapter;
use manifold_adapter_command::{After, CommandAdapter, Spec as CommandSpec};
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_editor::EditorAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_adapter_game::{ContactAdapter, GameAdapter, GamePlaceAdapter};
use manifold_adapter_level::ControlAdapter;
use manifold_adapter_media::{MediaAdapter, MusicLibraryAdapter};
use manifold_adapter_notification::NotificationAdapter;
use manifold_adapter_pin::PinAdapter;
use manifold_adapter_player::PlayerAdapter;
use manifold_adapter_query::QueryAdapter;
use manifold_adapter_repository::RepositoryAdapter;
use manifold_adapter_secret::SecretAdapter;
use manifold_adapter_text::TextAdapter;
use manifold_adapter_web::{TabAdapter, UrlAdapter};
use manifold_adapter_window::WindowAdapter;
use manifold_adapter_workspace::WorkspaceAdapter;
use manifold_core::Core;
use manifold_integrator::Integrator;
use manifold_integrator_clipboard::ClipboardIntegrator;
use manifold_integrator_command::CommandIntegrator;
use manifold_integrator_counter::CounterIntegrator;
use manifold_integrator_emacs::EmacsIntegrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_integrator_git::GitIntegrator;
use manifold_integrator_mpd::MpdIntegrator;
use manifold_integrator_mpris::MprisIntegrator;
pub use manifold_integrator_mpris::surface_raster;
use manifold_integrator_mpv::MpvIntegrator;
use manifold_integrator_notifications::NotificationsIntegrator;
use manifold_integrator_pass::PassIntegrator;
use manifold_integrator_pipewire::Outputs;
use manifold_integrator_process::ProcessIntegrator;
use manifold_integrator_qutebrowser::QutebrowserIntegrator;
use manifold_integrator_stdin::StdinIntegrator;
use manifold_integrator_stdout::StdoutIntegrator;
use manifold_integrator_steam::SteamIntegrator;
use manifold_provider::Provider;
use manifold_provider_applications::{ApplicationsProvider, WorkspacesProvider};
use manifold_provider_audio::AudioProvider;
use manifold_provider_browser::BrowserProvider;
use manifold_provider_clipboard::ClipboardProvider;
use manifold_provider_counter::CounterProvider;
use manifold_provider_editor::EditorProvider;
use manifold_provider_emoji::EmojiProvider;
use manifold_provider_files::FilesProvider;
use manifold_provider_games::GamesProvider;
use manifold_provider_music::MusicProvider;
use manifold_provider_notifications::NotificationsProvider;
use manifold_provider_pass::PassProvider;
use manifold_provider_pins::PinsProvider;
use manifold_provider_repository::RepositoryProvider;
use manifold_provider_stdin::StdinProvider;
use manifold_provider_system::SystemProvider;
use manifold_provider_values::ValuesProvider;
use manifold_provider_web::SearchProvider;
use manifold_vocab::{ActionId, Key};

/// How long the first frame waits for piped input to finish. The first
/// hundred milliseconds are the budget (§1.2); the Wayland first frame costs
/// about ten empty and fifty-odd with a query, so this stays well inside it.
const FIRST_FRAME_GRACE: std::time::Duration = std::time::Duration::from_millis(25);

/// The global session. Order only breaks ties between equal weights (§10.6).
/// Domains that must be addressed are here so that `@` can reach them (§8.5).
const GLOBAL: &str = "apps,workspaces,games,editor,repository,browser,files,music,emoji,clipboard,notifications,pass,audio,system,web";
const LEGACY_OUTPUTS: &str = "outputs";
const LEGACY_YOUTUBE: &str = "yt";
const DEFAULT_SEARCH_URL: &str = "https://search.brave.com/search?q={query}";
const YOUTUBE_SEARCH_URL: &str = "https://www.youtube.com/results?search_query={query}";

/// A pipe or redirected file is content to choose from (§7.2). A terminal, or
/// the `/dev/null` a key binding supplies, is not.
fn stdin_is_content() -> bool {
    std::fs::metadata("/dev/stdin").is_ok_and(|stdin| {
        let kind = stdin.file_type();
        kind.is_fifo() || kind.is_file()
    })
}

/// Whether an answer was written to standard output. Wiring holds it because
/// it alone sees both the Integrator that sets it and the binary that exits
/// (§4.2: an Integrator cannot reach Core, and Core never learns that exit
/// statuses exist).
static CHOSEN: std::sync::OnceLock<std::sync::Arc<std::sync::atomic::AtomicBool>> =
    std::sync::OnceLock::new();

fn chosen() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    CHOSEN.get_or_init(Default::default).clone()
}

/// The status to exit with once the session has ended (§7.2). Choosing from
/// piped content answers with 0, and with 1 for leaving without an answer, as
/// a script's `if choice=$(…)` expects. Any other session has no answer to
/// give and exits 0.
pub fn exit_status() -> i32 {
    let answered = chosen().load(std::sync::atomic::Ordering::SeqCst);
    if requested().is_none() && !answered {
        1
    } else {
        0
    }
}

/// Which launcher this invocation asks for, so that asking twice can be told
/// from asking for another. None when it chooses from piped content.
pub fn invocation() -> Option<String> {
    let providers = requested()?;
    Some(match start_expression() {
        Some(start) => format!("{providers} {start}"),
        None => providers,
    })
}

/// What identifies a version of the config file without reading it: when it
/// changed and how long it is, or that there is none.
type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp() -> Stamp {
    let meta = std::fs::metadata(manifold_config::Config::path()?).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

static CONFIG: std::sync::Mutex<Option<(Stamp, std::sync::Arc<manifold_config::Config>)>> =
    std::sync::Mutex::new(None);

/// The user's configuration. Absent is the complete default, so nothing here is
/// needed for a working session (`manifold-config`). Read when first needed and
/// again only when [`reload_config`] finds the file changed, so a session never
/// sees it change under it.
fn config() -> std::sync::Arc<manifold_config::Config> {
    let mut held = CONFIG.lock().expect("config lock");
    held.get_or_insert_with(|| (stamp(), load_config()))
        .1
        .clone()
}

/// The ways a session can be opened by name: these, and what the config adds.
/// A preset of the config's with one of these names replaces it, and one with
/// one of these keys takes the key from it.
fn default_presets() -> Vec<manifold_config::Preset> {
    [
        ("search", Some(' '), "", "", false, false),
        ("clipboard", Some('/'), "clipboard", "", false, false),
        ("emoji", Some('.'), "emoji", "", false, false),
        ("pass", Some('p'), "pass", "", false, false),
        ("browser", Some('b'), "browser", "", false, false),
        ("music", Some('m'), "music", "", false, false),
        ("players", None, "audio", "#players", false, false),
        ("outputs", Some('v'), "audio", "#outputs", false, false),
        ("games", Some('g'), "games", "", false, false),
        ("windows", Some('w'), "apps", "#running", true, false),
        // About the window in front: for a compositor binding.
        ("here", None, "", "", false, true),
    ]
    .into_iter()
    .map(
        |(name, key, providers, start, step, attach)| manifold_config::Preset {
            name: name.to_string(),
            key,
            providers: providers.to_string(),
            start: start.to_string(),
            step,
            attach,
            bar: false,
        },
    )
    .collect()
}

pub fn presets() -> Vec<manifold_config::Preset> {
    merge_presets(default_presets(), &config().presets)
}

fn merge_presets(
    mut presets: Vec<manifold_config::Preset>,
    theirs: &[manifold_config::Preset],
) -> Vec<manifold_config::Preset> {
    for added in theirs {
        for preset in &mut presets {
            if preset.key == added.key {
                preset.key = None;
            }
        }
        match presets.iter_mut().find(|preset| preset.name == added.name) {
            Some(preset) => *preset = added.clone(),
            None => presets.push(added.clone()),
        }
    }
    presets
}

/// Whether the config file changed since it was read, and if so reads it again.
/// A daemon asks before it begins a session and rebuilds its Cores when this is
/// true, so editing the file applies on the next launch with nothing to restart
/// (§14). The stamp is taken before the read: a write in between is seen next
/// time and not lost.
pub fn reload_config() -> bool {
    let now = stamp();
    let mut held = CONFIG.lock().expect("config lock");
    match held.as_ref() {
        Some((then, _)) if *then == now => false,
        Some(_) => {
            *held = Some((now, load_config()));
            true
        }
        // Never read: the first read is not a change.
        None => false,
    }
}

fn load_config() -> std::sync::Arc<manifold_config::Config> {
    let config = vetted(manifold_config::Config::load());
    // Also said where a terminal can see it: a launcher started by a key
    // binding has nowhere to print, and the card is only found by typing
    // `config` or listing `@searches`.
    for problem in &config.problems {
        eprintln!("manifold config: {}", problem.say());
    }
    std::sync::Arc::new(config)
}

/// `config` with what only this build can judge taken out and reported.
fn vetted(mut config: manifold_config::Config) -> manifold_config::Config {
    {
        let (_, problems) = global_without(&config.disabled);
        config.problems.extend(problems);
        let (keys, fixed): (Vec<_>, Vec<_>) = std::mem::take(&mut config.keys)
            .into_iter()
            .partition(|(_, key)| {
                key.is_none_or(|key| {
                    !manifold_core::Bindings::is_fixed(&Key::char(key).with_control())
                })
            });
        config.keys = keys;
        config.problems.extend(
            fixed
                .into_iter()
                .map(|(action, _)| manifold_config::Problem {
                    at: format!("[keys] {action}"),
                    message: "that key already means something everywhere".to_string(),
                }),
        );
        let (presets, unknown): (Vec<_>, Vec<_>) = std::mem::take(&mut config.presets)
            .into_iter()
            .partition(|preset| {
                preset.providers.is_empty() || check_providers(&preset.providers).is_ok()
            });
        config.presets = presets;
        config
            .problems
            .extend(unknown.into_iter().map(|preset| manifold_config::Problem {
                at: format!("preset \"{}\"", preset.name),
                message: "names a Provider that does not exist".to_string(),
            }));
        config
    }
}

/// Everything wrong with the config file as it is now, one line each: what
/// `vetted` finds, and each saved search Core cannot read (§12.5). Nothing is
/// run and nothing searched.
pub fn check_config() -> Vec<String> {
    let config = vetted(manifold_config::Config::load());
    let mut problems: Vec<String> = config
        .problems
        .iter()
        .map(manifold_config::Problem::say)
        .collect();
    if !config.searches.is_empty() {
        // The default session's Modifiers are what a saved search may use.
        let core = core_for(&global_without(&config.disabled).0);
        for search in &config.searches {
            if let Err(found) = core.saved_search(&search.query) {
                problems.extend(
                    found
                        .into_iter()
                        .map(|problem| format!("search \"{}\": {}", search.name, problem.say())),
                );
            }
        }
    }
    problems
}

/// The default session's Providers, for what reports on them.
pub fn default_providers() -> Vec<String> {
    default_session().split(',').map(str::to_string).collect()
}

/// What was skipped or ignored in the configuration, one line each, for a
/// card to show (a file nobody is watching must not fail silently).
pub fn config_problems() -> Vec<String> {
    config()
        .problems
        .iter()
        .map(manifold_config::Problem::say)
        .collect()
}

/// The global session less what the user turned off. Turning off is all the
/// configuration can do to the set (it can add nothing), and the Providers
/// named must be ones the global session has. If everything were turned off the
/// session would be a launcher with nothing in it, so that is ignored, loudly.
fn global_without(disabled: &[String]) -> (String, Vec<manifold_config::Problem>) {
    let mut problems = Vec::new();
    let known: Vec<_> = GLOBAL.split(',').collect();
    for name in disabled {
        if name != "players" && name != LEGACY_YOUTUBE && !known.contains(&name.as_str()) {
            problems.push(manifold_config::Problem {
                at: "[providers] disable".to_string(),
                message: format!("`{name}` is not in the default session"),
            });
        }
    }
    let kept: Vec<_> = known
        .iter()
        .copied()
        .filter(|name| {
            !disabled
                .iter()
                .any(|off| off == name || (off == "players" && *name == "audio"))
        })
        .collect();
    if kept.is_empty() {
        problems.push(manifold_config::Problem {
            at: "[providers] disable".to_string(),
            message: "that would leave no Providers, so it is ignored".to_string(),
        });
        return (GLOBAL.to_string(), problems);
    }
    (kept.join(","), problems)
}

/// The saved searches and config problems, as the Provider that shows them.
fn saved() -> manifold_provider_saved::SavedProvider {
    let config = config();
    manifold_provider_saved::SavedProvider::new(
        config
            .searches
            .iter()
            .map(|search| (search.name.clone(), search.query.clone()))
            .collect(),
        config_problems(),
    )
}

/// The default session: the global one less what the user turned off, and the
/// saved searches only if there is something to show. A user with no config
/// gets exactly the session there was before there was a config.
pub fn default_session() -> String {
    session_with(&config().disabled, !saved().is_empty())
}

fn session_with(disabled: &[String], has_saved: bool) -> String {
    let mut session = global_without(disabled).0;
    if has_saved {
        session.push_str(",saved");
    }
    session
}

/// The Providers asked for, comma separated. Asking for them by name with
/// `MANIFOLD_PROVIDER` is explicit and is never second-guessed by the config.
fn requested() -> Option<String> {
    std::env::var("MANIFOLD_PROVIDER")
        .ok()
        .or_else(|| (!stdin_is_content()).then(default_session))
}

/// Which tab-separated fields of each piped line to show, from
/// `MANIFOLD_COLUMNS=2,3` (counted from one). Exits with a message where it
/// is not a list of such numbers.
fn columns() -> Option<Vec<usize>> {
    let spec = std::env::var("MANIFOLD_COLUMNS").ok()?;
    if spec.trim().is_empty() {
        return None;
    }
    let parsed: Result<Vec<usize>, _> = spec.split(',').map(|n| n.trim().parse()).collect();
    match parsed {
        Ok(columns) if columns.iter().all(|column| *column >= 1) => Some(columns),
        _ => {
            eprintln!("unrecognised columns: {spec} (field numbers from 1, comma separated)");
            std::process::exit(1);
        }
    }
}

/// What piped content is called, if the invocation says (`dmenu -p`). Asking
/// for a name makes the session a mode of that content, so it is pinned like
/// any other (`begin`).
fn prompt() -> Option<String> {
    std::env::var("MANIFOLD_PROMPT")
        .ok()
        .filter(|prompt| !prompt.trim().is_empty())
        .filter(|_| requested().is_none())
}

/// What the session begins with already committed (`#running`), if the
/// invocation says.
fn start_expression() -> Option<String> {
    std::env::var("MANIFOLD_START")
        .ok()
        .filter(|start| !start.trim().is_empty())
}

/// The Providers this invocation asks for, or `None` where it chooses from
/// piped content. The launcher sends this to the daemon (§15); piped content
/// belongs to the invoking process and is never sent.
pub fn requested_session() -> Option<String> {
    requested()
}

/// What this invocation begins with already committed (`#running`), if it says.
pub fn requested_start() -> Option<String> {
    start_expression()
}

/// Opens the session on its start expression, from this process's environment.
pub fn begin(core: &mut Core) {
    begin_with(core, requested().as_deref(), start_expression().as_deref());
}

/// Opens the session on `start`. Running starts on the second item, as alt-tab
/// does: the list is most recent first, so the first is what is already in use.
/// `names` are the Providers the session has, none for piped content.
pub fn begin_with(core: &mut Core, names: Option<&str>, start: Option<&str>) {
    // A session opened on one Provider is that Provider's mode, so its scope
    // leads the expression: pinned, like whatever follows it. Piped content
    // and the global session are not modes of anything, unless a prompt names
    // the piped content.
    let alone = names.is_some_and(|names| !names.contains(',')) || prompt().is_some();
    // The pins are listed under their own scope, which is the one Provider
    // searched; the others are there only to say what a pinned Item is.
    let scope = if names == Some("system") {
        Some("@system".into())
    } else if names == Some("pins") {
        Some("@pins".to_string())
    } else {
        alone.then(|| core.sole_scope()).flatten()
    };
    let start = start.unwrap_or_default();
    // All aliases commit the canonical scope and qualifiers (§8, §12).
    let start = match names {
        Some(LEGACY_OUTPUTS) => format!("#outputs {start}"),
        Some("players") => format!("#players {start}"),
        Some(LEGACY_YOUTUBE) => format!("#youtube {start}"),
        _ => start.to_string(),
    };
    let expression = match scope {
        Some(scope) => format!("{scope} {start}"),
        None => start,
    };
    core.begin(&expression);
}

/// Where the notification history is sealed: state, like the usage record.
pub fn notifications_file() -> Option<PathBuf> {
    usage_record().and_then(|record| Some(record.parent()?.join("notifications")))
}

/// Where the usage record lives (§10.6): state worth keeping, but not config.
fn usage_record() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .map(|state| state.join("manifold/usage"))
}

/// Core with every role wired in. `MANIFOLD_PROVIDER` names the Providers,
/// comma separated; otherwise piped content is chosen from, and failing that
/// the session is global. Exits with a message if any of it cannot be built.
pub fn core() -> Core {
    build(requested().as_deref())
}

/// What the user has pinned. One book for the process: the daemon is one
/// process serving every session, and a pin made in a launcher is shown by the
/// bar, which is another session (§9.1). A process that is a single session
/// has its own, which nothing else reads.
fn pin_book() -> manifold_vocab::PinBook {
    static BOOK: std::sync::OnceLock<manifold_vocab::PinBook> = std::sync::OnceLock::new();
    BOOK.get_or_init(Default::default).clone()
}

/// Every Provider a session can name. Building with a name not in it exits the
/// process, so whatever takes names from someone else checks them here first.
pub const PROVIDERS: &[&str] = &[
    "apps",
    "workspaces",
    "files",
    "repository",
    "counter",
    "system",
    "games",
    "editor",
    "music",
    "emoji",
    "clipboard",
    "notifications",
    "pins",
    "audio",
    "browser",
    "pass",
    "web",
    "saved",
];

/// Whether every name is one `core_for` can build. A daemon calls this on what
/// a client sends: a client must not be able to end it with a misspelling.
pub fn check_providers(names: &str) -> Result<(), String> {
    match names.split(',').find(|name| {
        ![LEGACY_OUTPUTS, "players", LEGACY_YOUTUBE].contains(name) && !PROVIDERS.contains(name)
    }) {
        Some(name) => Err(format!("unrecognised provider: {name}")),
        None => Ok(()),
    }
}

/// Each name once, where it was first given. Two of one Provider would claim
/// the same scope twice, which ends the process at construction.
pub fn each_once(names: &str) -> String {
    let mut once: Vec<&str> = Vec::new();
    for name in names.split(',') {
        if !once.contains(&name) {
            once.push(name);
        }
    }
    once.join(",")
}

/// Core for the named Providers and no piped content, as the daemon builds it.
/// Reads nothing from this process's environment but the config.
pub fn core_for(names: &str) -> Core {
    build(Some(names))
}

/// The Providers whose Items can be pinned. A session on `pins` has them too,
/// without searching them: a pinned reading opens its Layer with what the
/// reading is and what else can be done with it, which only its own Provider
/// can say (§13.1), and Core asks every Provider it has.
const LIVE_PROVIDERS: &[&str] = &["system", "music"];

fn build(names: Option<&str>) -> Core {
    let configuration = config();
    let explicit_youtube =
        names.is_some_and(|names| names.split(',').any(|name| name == LEGACY_YOUTUBE));
    // A session on the pins carries what can be pinned, after them.
    let expanded = names.map(|names| {
        let mut all: Vec<&str> = names
            .split(',')
            .map(|name| match name {
                LEGACY_OUTPUTS | "players" => "audio",
                LEGACY_YOUTUBE => "web",
                _ => name,
            })
            .collect();
        if names == "system" {
            all.push("audio");
        }
        if all.contains(&"pins") {
            for live in LIVE_PROVIDERS {
                if !all.contains(live) {
                    all.push(live);
                }
            }
        }
        each_once(&all.join(","))
    });
    let names = expanded.as_deref();
    let has_web = names.is_some_and(|names| names.split(',').any(|name| name == "web"));
    let search_url = configuration
        .web
        .url
        .as_deref()
        .unwrap_or(DEFAULT_SEARCH_URL);
    let credential = has_web
        .then(manifold_config::Config::path)
        .flatten()
        .map(|config| config.with_file_name("brave-search-key"));
    let inline_results = credential.as_ref().is_some_and(|path| {
        path.symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file())
    });
    let suggestions = credential.is_some()
        && configuration
            .web
            .suggestions
            .unwrap_or(configuration.web.url.is_none() && inline_results);
    let youtube = explicit_youtube
        || !configuration
            .disabled
            .iter()
            .any(|name| name == LEGACY_YOUTUBE);
    let text_search = (has_web
        || names.is_some() && !configuration.disabled.iter().any(|name| name == "web"))
    .then_some(search_url);
    // Piped content is read from the first moment, on a thread of its own, so
    // that the rest of construction overlaps with the read (§1.2).
    let stdin = names.is_none().then(StdinIntegrator::from_stdin);
    let providers: Vec<Box<dyn Provider>> = match names {
        Some(names) => names
            .split(',')
            .map(|name| match name {
                "apps" => Box::new(ApplicationsProvider::from_environment()) as Box<dyn Provider>,
                "workspaces" => Box::new(WorkspacesProvider::from_environment()),
                "files" => Box::new(FilesProvider::from_home().unwrap_or_else(|err| {
                    eprintln!("failed to read home directory: {err}");
                    std::process::exit(1);
                })) as Box<dyn Provider>,
                "repository" => Box::new(RepositoryProvider::from_environment()),
                "counter" => Box::new(CounterProvider::new()),
                "system" => Box::new(SystemProvider::new().with_managers()),
                "games" => Box::new(GamesProvider::default()),
                "editor" => Box::new(EditorProvider::default()),
                "music" => Box::new(MusicProvider::new()),
                "emoji" => Box::new(EmojiProvider::from_environment()),
                "clipboard" => Box::new(ClipboardProvider),
                "notifications" => Box::new(NotificationsProvider),
                "pins" => Box::new(PinsProvider::new(pin_book()).resolve(
                    "audio",
                    manifold_provider_audio::AUDIO_SUBSCRIPTION,
                    manifold_provider_audio::refresh_pins,
                )),
                "audio" => Box::new(AudioProvider {
                    cycle: configuration.audio_cycle.clone(),
                    scenes: configuration.audio_scenes.clone(),
                    media_targets: configuration.media_targets.clone(),
                }),
                "browser" => Box::new(BrowserProvider::from_environment()),
                "pass" => Box::new(PassProvider::default()),
                "web" => Box::new(
                    SearchProvider::new(
                        search_url.to_string(),
                        suggestions,
                        youtube.then_some(YOUTUBE_SEARCH_URL),
                    )
                    .with_inline_results(inline_results),
                ),
                "saved" => Box::new(saved()),
                _ => {
                    eprintln!("unrecognised provider: {name}");
                    std::process::exit(1);
                }
            })
            .collect(),
        None => {
            let lines = StdinProvider::streaming();
            // What was typed is an answer unless the script says it must be
            // given one of its own lines (§7.2).
            let lines = match std::env::var("MANIFOLD_FORMAT").as_deref() {
                Ok("index") => lines.with_format(manifold_provider_stdin::Format::Index),
                Ok("line") | Err(_) => lines,
                Ok(other) => {
                    eprintln!("unrecognised format: {other} (line, index)");
                    std::process::exit(1);
                }
            };
            let lines = match columns() {
                Some(columns) => lines.with_columns(columns),
                None => lines,
            };
            let lines = match prompt() {
                Some(prompt) => lines.with_prompt(&prompt),
                None => lines,
            };
            vec![Box::new(if std::env::var_os("MANIFOLD_STRICT").is_some() {
                lines.without_free_text()
            } else {
                lines
            })]
        }
    };

    let commands = CommandAdapter::new(
        config()
            .commands
            .iter()
            .map(|command| CommandSpec {
                name: command.name.clone(),
                kind: command.kind.clone(),
                argv: command.argv.clone(),
                then: match command.outcome {
                    manifold_config::Outcome::Run => After::Run,
                    manifold_config::Outcome::Copy => After::Copy,
                    manifold_config::Outcome::Show => After::Show,
                },
            })
            .collect(),
    );
    let mut adapters: Vec<Box<dyn Adapter>> = vec![
        Box::new(ApplicationAdapter),
        Box::new(TextAdapter::new(text_search)),
        Box::new(ClippingAdapter::new(text_search)),
        Box::new(NotificationAdapter),
        Box::new(PinAdapter),
        Box::new(SecretAdapter),
        Box::new(UrlAdapter),
        Box::new(TabAdapter),
        Box::new(WindowAdapter),
        Box::new(WorkspaceAdapter),
        Box::new(FileAdapter),
        Box::new(ContainerAdapter),
        Box::new(QueryAdapter),
        Box::new(RepositoryAdapter),
        Box::new(MediaAdapter),
        Box::new(MusicLibraryAdapter),
        Box::new(GameAdapter),
        Box::new(ContactAdapter),
        Box::new(GamePlaceAdapter),
        Box::new(PlayerAdapter),
        Box::new(ControlAdapter::Default),
        Box::new(ControlAdapter::Mute),
        Box::new(ControlAdapter::Level),
        Box::new(ControlAdapter::Left),
        Box::new(ControlAdapter::Right),
        Box::new(ControlAdapter::Stereo),
        Box::new(manifold_adapter_level::SceneAdapter),
        Box::new(manifold_adapter_level::BalanceAdapter),
        Box::new(ControlAdapter::Move),
        Box::new(ControlAdapter::Device),
        Box::new(ControlAdapter::Preference),
        Box::new(EditorAdapter),
        Box::new(ChoiceAdapter),
    ];
    // Only when the user has written one: with no commands the session has
    // neither the Adapter nor the Integrator, as it did not before.
    let has_commands = !commands.is_empty();
    if has_commands {
        adapters.push(Box::new(commands));
    }
    // A session on these alone (the bar, the toasts, a reading, the player)
    // never asks a window question, a web search or a video, and each of those
    // is a process of its own that costs a spawn, confinement and a handshake
    // before the session can open. It does not start them (§1.2).
    const LIVE_ONLY: &[&str] = &["notifications", "pins", "audio", "system", "music"];
    let live_only =
        names.is_some_and(|names| names.split(',').all(|name| LIVE_ONLY.contains(&name)));
    let mut integrators: Vec<Box<dyn Integrator>> = vec![
        Box::new(GitIntegrator),
        Box::new(FilesystemIntegrator::default()),
        Box::new(CounterIntegrator::new()),
        Box::new(MpdIntegrator::new()),
        Box::new(MpvIntegrator::default()),
        Box::new(ProcessIntegrator),
        Box::new(ClipboardIntegrator::default()),
        Box::new(NotificationsIntegrator::default()),
        Box::new(PassIntegrator::from_environment()),
        Box::new(QutebrowserIntegrator::from_environment()),
        Box::new(SteamIntegrator::from_environment()),
        Box::new(EmacsIntegrator::default()),
        Box::new(MprisIntegrator::with_local_artwork(
            configuration.local_artwork.unwrap_or(true),
        )),
        Box::new(Outputs::with_pairs(configuration.audio_pairs.clone())),
        Box::new(StdoutIntegrator::new(chosen())),
    ];
    if names.is_none_or(|list| list.split(',').any(|n| n == "system")) {
        static SYSTEM: manifold_integrator_sandbox::SharedWorker =
            manifold_integrator_sandbox::SharedWorker::new();
        let worker = SYSTEM.integrator(manifold_integrator_sandbox::Worker {
            binary: "manifold-system-worker",
            codecs: vec![],
            allowed: vec![],
            kinds: &[],
            subscriptions: &[],
            session_environment: false,
            credential_file: None,
        });
        integrators.push(Box::new(manifold_integrator_system::Hosted(worker)));
        integrators.push(Box::new(manifold_integrator_systemd::Managers::default()));
    }
    if !live_only {
        integrators.push(hyprland_worker());
        if (inline_results || suggestions)
            && let Some(credential) = credential
        {
            integrators.push(brave_worker(credential));
        }
    }
    if has_commands {
        integrators.push(Box::new(CommandIntegrator));
    }
    if let Some(stdin) = stdin {
        // A fast producer, or a file, has finished well inside this, so the
        // first listing is whole. A slow one costs the first frame this much
        // and no more: what has arrived is shown and the rest follows live
        // (§1.2, §7.1).
        stdin.wait_for_end(FIRST_FRAME_GRACE);
        integrators.push(Box::new(stdin));
    }
    let mut core = Core::new(providers, adapters, integrators).unwrap_or_else(|conflict| {
        eprintln!("registration conflict at startup: {conflict:?}");
        std::process::exit(1);
    });
    if let Some(record) = usage_record() {
        core.record_usage_in(record);
    }
    core.alias_query(Some("system"), "#audio", "audio", "outputs");
    core.alias_query(None, "@players", "audio", "players");
    core.use_pins(pin_book());
    core.add_value_provider(Box::new(ValuesProvider));
    core.set_key_overrides(config().keys.iter().map(|(action, key)| {
        (
            ActionId::from_str(action),
            key.map(|key| Key::char(key).with_control()),
        )
    }));
    core
}

/// The Hyprland Integrator, in its own confined process (§15, `docs/decisions`).
/// It is given the session's environment, since which compositor it talks to is
/// the session's to say (§15), and nothing else of the user's.
fn hyprland_worker() -> Box<dyn Integrator> {
    static ONE: manifold_integrator_sandbox::SharedWorker =
        manifold_integrator_sandbox::SharedWorker::new();
    ONE.integrator(manifold_integrator_sandbox::Worker {
        binary: "manifold-hyprland-worker",
        codecs: manifold_integrator_hyprland::codecs(),
        allowed: Vec::new(),
        kinds: &[
            "attachment",
            "window-list",
            "window-focus",
            "window-close",
            "application-raise",
            "workspace-list",
            "workspace-focus",
        ],
        subscriptions: &[],
        session_environment: true,
        credential_file: None,
    })
}

/// The Brave Integrator, in its own confined process (§15, `docs/decisions`).
fn brave_worker(credential: PathBuf) -> Box<dyn Integrator> {
    static ONE: manifold_integrator_sandbox::SharedWorker =
        manifold_integrator_sandbox::SharedWorker::new();
    ONE.integrator(manifold_integrator_sandbox::Worker {
        binary: "manifold-brave-worker",
        codecs: manifold_integrator_brave::codecs(),
        allowed: manifold_integrator_brave::allowed(),
        kinds: &["search-suggest", "web-search"],
        subscriptions: &["search-suggestions", "web-search"],
        session_environment: false,
        credential_file: Some(credential),
    })
}

#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn every_name_the_global_session_uses_can_be_built() {
        assert_eq!(check_providers(GLOBAL), Ok(()));
        assert!(check_providers("system,nonesuch").is_err());
        assert!(check_providers("").is_err());
    }

    fn off(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn with_no_config_the_default_session_is_exactly_the_global_one() {
        assert_eq!(session_with(&[], false), GLOBAL);
    }

    #[test]
    fn saved_searches_join_the_session_only_when_there_is_something_to_show() {
        assert_eq!(session_with(&[], true), format!("{GLOBAL},saved"));
        assert!(session_with(&off(&["games"]), true).ends_with(",saved"));
    }

    #[test]
    fn nothing_turned_off_is_the_global_session() {
        let (session, problems) = global_without(&[]);
        assert_eq!(session, GLOBAL);
        assert!(problems.is_empty());
    }

    #[test]
    fn a_provider_turned_off_is_gone_and_the_order_of_the_rest_is_kept() {
        let (session, problems) = global_without(&off(&["games", "yt"]));
        assert!(problems.is_empty());
        assert_eq!(
            session,
            "apps,workspaces,editor,repository,browser,files,music,emoji,clipboard,notifications,pass,audio,system,web"
        );
    }

    #[test]
    fn a_name_the_session_does_not_have_is_reported_and_changes_nothing() {
        let (session, problems) = global_without(&off(&["nonesuch"]));
        assert_eq!(session, GLOBAL);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].message.contains("nonesuch"));
    }

    #[test]
    fn turning_everything_off_is_ignored_and_says_so() {
        let all: Vec<String> = GLOBAL.split(',').map(str::to_string).collect();
        let (session, problems) = global_without(&all);
        assert_eq!(session, GLOBAL);
        assert_eq!(problems.len(), 1);
    }
}
