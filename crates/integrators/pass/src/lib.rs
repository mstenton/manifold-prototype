//! `pass`, the password store (§4, §5.1): its layout on disk and its commands.
//! Nothing here holds a decrypted secret.

use std::{
    io::{ErrorKind, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use manifold_integrator::Integrator;
use manifold_integrator::PerLaunch;
use manifold_protocols::{
    AddSecretRequest, CopySecretRequest, DeleteSecretRequest, EditSecretRequest,
    OpenSecretUrlRequest, RenameSecretRequest, SecretField, SecretListRequest, SecretStore,
    ShowSecretRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SecretPrompt, SourceRequest, SourceResponse,
    Unavailable,
};

const COPY_SCRIPT: &str = include_str!("copy.sh");
const CHANGE_SCRIPT: &str = include_str!("change.sh");
/// Run a command in a terminal and keep its window until it has been read.
const THEN_WAIT: &str = "\"$@\"; printf '\\nEnter to close '; read -r _";
/// The store is opened by the key it is encrypted to, so the passphrase is
/// that key's, not any entry's password.
const UNLOCK: SecretPrompt = SecretPrompt {
    purpose: "Unlock password store",
    secret: "GPG key passphrase",
};
/// `pass`'s own default for how long a copied secret stays.
const DEFAULT_CLIP_SECONDS: &str = "45";

pub struct PassIntegrator {
    store: PathBuf,
    clip_seconds: String,
    /// What `pass edit` will open. Unset, it would fall back to vi.
    editor: Option<String>,
    /// Prepended to `PATH` for what is run; tests put stand-ins there.
    tools: Option<PathBuf>,
    listed: PerLaunch<SecretStore>,
}

impl PassIntegrator {
    pub fn from_environment() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let store = std::env::var_os("PASSWORD_STORE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".password-store"));
        let clip_seconds = std::env::var("PASSWORD_STORE_CLIP_TIME")
            .ok()
            .filter(|value| value.parse::<u32>().is_ok())
            .unwrap_or_else(|| DEFAULT_CLIP_SECONDS.to_string());
        Self {
            store,
            clip_seconds,
            editor: manifold_integrator::environment::var("EDITOR")
                .map(|v| v.to_string_lossy().into_owned())
                .ok_or(std::env::VarError::NotPresent)
                .ok()
                .filter(|editor| !editor.trim().is_empty()),
            tools: None,
            listed: PerLaunch::default(),
        }
    }

    fn list(&self) -> Result<SecretStore, Unavailable> {
        if !self.store.is_dir() {
            return Err(Unavailable::NotInstalled);
        }
        Ok(self
            .listed
            .get_or_read(|| {
                let mut entries = Vec::new();
                let mut modified = std::collections::BTreeMap::new();
                collect(&self.store, "", &mut entries, &mut modified);
                entries.sort();
                SecretStore { entries, modified }
            })
            .as_ref()
            .clone())
    }

    fn command(&self, program: &str) -> Command {
        let mut command = manifold_integrator::environment::command(program);
        if let Some(tools) = &self.tools {
            let path = manifold_integrator::environment::var("PATH")
                .map(|v| v.to_string_lossy().into_owned())
                .ok_or(std::env::VarError::NotPresent)
                .unwrap_or_default();
            command.env("PATH", format!("{}:{path}", tools.display()));
        }
        command
    }

    /// Runs `then` once the key agent can open `entry`, so that nothing
    /// detached ever has to prompt. Without a passphrase this only asks the
    /// agent; with one, opening the entry leaves the agent remembering it.
    fn unlocked(
        &self,
        entry: &str,
        passphrase: Option<&str>,
        then: impl FnOnce() -> Result<Outcome, Unavailable>,
    ) -> Result<Outcome, Unavailable> {
        // An entry that is not there is for `pass` to complain about.
        if !self.holds(entry) {
            return then();
        }
        let mut command = self.command("gpg");
        command.args(["--batch", "--quiet", "--pinentry-mode"]);
        match passphrase {
            // Over a pipe: never an argument or the environment.
            Some(_) => command.args(["loopback", "--passphrase-fd", "0"]),
            None => command.arg("error"),
        };
        let mut child = command
            .arg("--decrypt")
            .arg(self.store.join(format!("{entry}.gpg")))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })?;
        if let (Some(passphrase), Some(mut stdin)) = (passphrase, child.stdin.take()) {
            // A gpg that has already given up reports it in its status.
            let _ = writeln!(stdin, "{passphrase}");
        }
        let opened = manifold_integrator::environment::finish(child)
            .map_err(|error| match error.kind() {
                ErrorKind::TimedOut => Unavailable::TimedOut,
                _ => Unavailable::Failed,
            })?
            .status
            .success();
        match (opened, passphrase) {
            (true, _) => then(),
            (false, None) => Ok(Outcome::NeedsSecret(UNLOCK)),
            (false, Some(_)) => Err(Unavailable::Failed),
        }
    }

    /// Starts something that outlives the launcher, in its own process group
    /// with no inherited streams.
    fn detach(&self, mut command: Command) -> Result<Outcome, Unavailable> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|child| {
                manifold_integrator::environment::detached(child);
                Outcome::Succeeded
            })
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })
    }

    /// Fetches one field in the background; `field` is the script's word for it.
    fn fetch(&self, entry: &str, field: &str) -> Result<Outcome, Unavailable> {
        let mut command = self.command("sh");
        command.args(["-c", COPY_SCRIPT, "sh", entry, field, &self.clip_seconds]);
        self.detach(command)
    }

    fn in_terminal(&self, words: &[&str]) -> Result<Outcome, Unavailable> {
        let prefix = manifold_desktop_entry::terminal_prefix(
            manifold_integrator::environment::var("TERMINAL")
                .map(|v| v.to_string_lossy().into_owned())
                .ok_or(std::env::VarError::NotPresent)
                .ok()
                .as_deref(),
            manifold_desktop_entry::installed,
        )
        .ok_or(Unavailable::NotInstalled)?;
        let (program, arguments) = prefix.split_first().ok_or(Unavailable::Failed)?;
        let mut command = self.command(program);
        command.args(arguments).args(words);
        self.detach(command)
    }

    /// Opens the entry in the person's editor. The window stays if that fails,
    /// so the editor's complaint can be read.
    fn edit(&self, entry: &str) -> Result<Outcome, Unavailable> {
        if self.editor.is_none() {
            // The reason set is closed (§11.5), so the words go separately.
            let mut say = self.command("notify-send");
            say.args(["-a", "Manifold", "Manifold", "EDITOR is not set"]);
            let _ = self.detach(say);
            return Err(Unavailable::Disabled);
        }
        let script = "\"$@\" || { printf '\\nEnter to close '; read -r _; }";
        // No `--`: `pass edit` counts its arguments and takes exactly one.
        self.in_terminal(&["sh", "-c", script, "sh", "pass", "edit", entry])
    }

    fn holds(&self, entry: &str) -> bool {
        self.store.join(format!("{entry}.gpg")).is_file()
    }

    /// The name a new entry may take. `pass` replaces an existing file without
    /// asking when it has no terminal, and moves into a directory of the same
    /// name, so both are refused here.
    fn vacant(&self, typed: &str) -> Result<String, Unavailable> {
        let name = entry_name(typed).ok_or(Unavailable::Failed)?;
        if self.holds(&name) || self.store.join(&name).is_dir() {
            return Err(Unavailable::Failed);
        }
        Ok(name)
    }

    /// Changes the store in the background and says how it went.
    fn change(&self, done: &str, failed: &str, words: &[&str]) -> Result<Outcome, Unavailable> {
        let mut command = self.command("sh");
        command
            .args(["-c", CHANGE_SCRIPT, "sh", done, failed])
            .args(words);
        self.detach(command)
    }
}

/// Every `*.gpg` below `directory` as a store entry name, and when its file
/// was last written. Hidden directories are `pass`'s and git's own.
fn collect(
    directory: &Path,
    prefix: &str,
    entries: &mut Vec<String>,
    modified: &mut std::collections::BTreeMap<String, i64>,
) {
    let Ok(listing) = std::fs::read_dir(directory) else {
        return;
    };
    for found in listing.flatten() {
        let name = found.file_name();
        let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
            continue;
        };
        if found.path().is_dir() {
            collect(
                &found.path(),
                &format!("{prefix}{name}/"),
                entries,
                modified,
            );
        } else if let Some(entry) = name.strip_suffix(".gpg") {
            let entry = format!("{prefix}{entry}");
            let written = found
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|since| i64::try_from(since.as_secs()).ok());
            if let Some(written) = written {
                modified.insert(entry.clone(), written);
            }
            entries.push(entry);
        }
    }
}

/// A typed path as an entry name, or nothing if it cannot be one.
fn entry_name(typed: &str) -> Option<String> {
    let name = typed.trim().trim_start_matches('/');
    let name = name.strip_suffix(".gpg").unwrap_or(name);
    name.split('/')
        .all(|part| {
            !part.is_empty() && !part.starts_with('.') && !part.chars().any(char::is_control)
        })
        .then(|| name.to_string())
}

impl Integrator for PassIntegrator {
    fn end_launch(&self) {
        self.listed.forget();
    }

    fn serves(&self) -> Vec<RequestKind> {
        [
            "secret-list",
            "secret-copy",
            "secret-open-url",
            "secret-edit",
            "secret-show",
            "secret-add",
            "secret-rename",
            "secret-delete",
        ]
        .map(|kind| RequestKind(kind.into()))
        .into()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if !request.payload.is::<SecretListRequest>() {
            return Err(Unavailable::Failed);
        }
        Ok(SourceResponse {
            payload: Box::new(self.list()?),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let payload = &request.payload;
        if let Some(request) = payload.downcast_ref::<CopySecretRequest>() {
            let field = match request.field {
                SecretField::Password => "password",
                SecretField::Username => "username",
                SecretField::Url => "url",
                SecretField::OneTimeCode => "code",
            };
            return self.unlocked(&request.entry, request.unlock.as_deref(), || {
                self.fetch(&request.entry, field)
            });
        }
        if let Some(request) = payload.downcast_ref::<OpenSecretUrlRequest>() {
            return self.unlocked(&request.entry, request.unlock.as_deref(), || {
                self.fetch(&request.entry, "open")
            });
        }
        if let Some(request) = payload.downcast_ref::<EditSecretRequest>() {
            // Say there is no editor before asking for a passphrase.
            if self.editor.is_none() {
                return self.edit(&request.entry);
            }
            return self.unlocked(&request.entry, request.unlock.as_deref(), || {
                self.edit(&request.entry)
            });
        }
        if let Some(request) = payload.downcast_ref::<ShowSecretRequest>() {
            let show = if request.password {
                "pass show -- \"$1\""
            } else {
                "pass show -- \"$1\" | tail -n +2"
            };
            let script = format!("{show}; printf '\\nEnter to close '; read -r _");
            return self.unlocked(&request.entry, request.unlock.as_deref(), || {
                self.in_terminal(&["sh", "-c", &script, "sh", &request.entry])
            });
        }
        if let Some(request) = payload.downcast_ref::<AddSecretRequest>() {
            let name = self.vacant(&request.entry)?;
            return self.in_terminal(&[
                "sh", "-c", THEN_WAIT, "sh", "pass", "insert", "-m", "--", &name,
            ]);
        }
        if let Some(request) = payload.downcast_ref::<RenameSecretRequest>() {
            // Submitting the name unchanged is leaving it as it is.
            if entry_name(&request.to).as_ref() == Some(&request.entry) {
                return Ok(Outcome::Succeeded);
            }
            let to = self.vacant(&request.to)?;
            if !self.holds(&request.entry) {
                return Err(Unavailable::Failed);
            }
            return self.change(
                &format!("Renamed {} to {to}", request.entry),
                &format!("Could not rename {}", request.entry),
                &["pass", "mv", "--", &request.entry, &to],
            );
        }
        if let Some(request) = payload.downcast_ref::<DeleteSecretRequest>() {
            if !self.holds(&request.entry) {
                return Err(Unavailable::Failed);
            }
            return self.change(
                &format!("Deleted {}", request.entry),
                &format!("Could not delete {}", request.entry),
                &["pass", "rm", "--force", "--", &request.entry],
            );
        }
        Err(Unavailable::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        time::{Duration, Instant},
    };

    fn integrator(root: &Path) -> PassIntegrator {
        PassIntegrator {
            store: root.join("store"),
            clip_seconds: "0".to_string(),
            editor: None,
            tools: Some(root.join("bin")),
            listed: PerLaunch::default(),
        }
    }

    fn root(test: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("manifold-pass-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        root
    }

    #[test]
    fn listing_names_every_entry_and_nothing_of_gits() {
        let root = root("list");
        for file in ["web/example.org/ann.gpg", "wifi.gpg", ".git/objects/x.gpg"] {
            let path = root.join("store").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let listed = integrator(&root).list().unwrap();
        assert_eq!(listed.entries, ["web/example.org/ann", "wifi"]);
        // When each was written, from the files, and nothing of git's.
        assert_eq!(
            listed.modified.keys().collect::<Vec<_>>(),
            ["web/example.org/ann", "wifi"]
        );
        assert!(
            listed
                .modified
                .values()
                .all(|seconds| *seconds > 1_000_000_000)
        );
    }

    /// Stand-ins record what they were given, so the script can be checked
    /// without a store, a key or a clipboard.
    #[test]
    fn a_field_is_copied_as_sensitive_and_then_cleared() {
        let root = root("copy");
        let log = root.join("log");
        let stand_in = |name: &str, body: &str| {
            let path = root.join("bin").join(name);
            fs::write(
                &path,
                format!("#!/bin/sh\nlog='{}'\n{body}\n", log.display()),
            )
            .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        };
        stand_in(
            "pass",
            "printf 'made-up-password\\nUser Name: x\\nUsername:  ann \\n'",
        );
        stand_in("wl-copy", "echo \"wl-copy $*: $(cat)\" >> \"$log\"");
        stand_in("wl-paste", "printf ann");
        stand_in("notify-send", ":");

        integrator(&root)
            .invoke(&InvocationRequest {
                kind: RequestKind("secret-copy".into()),
                payload: Box::new(CopySecretRequest {
                    entry: "web/example.org".to_string(),
                    field: SecretField::Username,
                    unlock: None,
                }),
            })
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let expected = "wl-copy --sensitive: ann\nwl-copy --clear: \n";
        while fs::read_to_string(&log).unwrap_or_default() != expected && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(fs::read_to_string(&log).unwrap(), expected);
    }

    #[test]
    fn a_new_name_never_lands_on_what_is_there() {
        let root = root("names");
        fs::create_dir_all(root.join("store/web")).unwrap();
        fs::write(root.join("store/web/a.gpg"), "").unwrap();
        let integrator = integrator(&root);
        assert_eq!(integrator.vacant(" /web/b.gpg ").unwrap(), "web/b");
        for refused in ["web/a", "web", "", "web/", "a//b", "../a", ".git/x", "a\nb"] {
            assert!(integrator.vacant(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn editing_without_an_editor_is_refused_and_said() {
        let root = root("editor");
        let log = root.join("log");
        let path = root.join("bin/notify-send");
        fs::write(
            &path,
            format!("#!/bin/sh\necho \"$4\" > '{}'\n", log.display()),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(integrator(&root).edit("web/a"), Err(Unavailable::Disabled));

        let deadline = Instant::now() + Duration::from_secs(5);
        while fs::read_to_string(&log).unwrap_or_default().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(fs::read_to_string(&log).unwrap(), "EDITOR is not set\n");
    }

    /// The stand-in opens only for the right passphrase on its input, and
    /// records its arguments, where a passphrase must never be.
    #[test]
    fn a_locked_entry_asks_and_the_passphrase_goes_by_pipe() {
        let root = root("unlock");
        let log = root.join("log");
        fs::create_dir_all(root.join("store")).unwrap();
        fs::write(root.join("store/a.gpg"), "").unwrap();
        let gpg = root.join("bin/gpg");
        fs::write(
            &gpg,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\nIFS= read -r given\n[ \"$given\" = 'made up' ]\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&gpg, fs::Permissions::from_mode(0o755)).unwrap();
        let integrator = integrator(&root);
        let ran = std::cell::Cell::new(0);
        let open = |passphrase| {
            integrator.unlocked("a", passphrase, || {
                ran.set(ran.get() + 1);
                Ok(Outcome::Succeeded)
            })
        };

        assert_eq!(open(None), Ok(Outcome::NeedsSecret(UNLOCK)));
        assert_eq!(open(Some("wrong")), Err(Unavailable::Failed));
        assert_eq!(ran.get(), 0);
        assert_eq!(open(Some("made up")), Ok(Outcome::Succeeded));
        assert_eq!(ran.get(), 1);
        let arguments = fs::read_to_string(&log).unwrap();
        assert!(!arguments.contains("made up") && !arguments.contains("wrong"));
    }
}
