//! Starting programs (§4, §5.1): applications, terminals, and whatever the
//! desktop opens a file or an address with.

use std::{os::unix::process::CommandExt, process::Stdio};

use manifold_desktop_entry::DesktopEntry;
use manifold_integrator::Integrator;
use manifold_protocols::{
    LaunchApplicationRequest, OpenPathRequest, OpenTerminalRequest, OpenUrlRequest,
};
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

/// How long the question of which browser is the default may take. It decides
/// only what is brought forward, so it is not worth waiting long for.
const LOOKUP: std::time::Duration = std::time::Duration::from_millis(500);

pub struct ProcessIntegrator;

impl Integrator for ProcessIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("application-launch".into()),
            RequestKind("path-open".into()),
            RequestKind("url-open".into()),
            RequestKind("terminal-open".into()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<OpenPathRequest>() {
            return open(&request.path);
        }
        if let Some(request) = request.payload.downcast_ref::<OpenUrlRequest>() {
            return browse(&request.url);
        }
        if let Some(request) = request.payload.downcast_ref::<OpenTerminalRequest>() {
            let words = manifold_desktop_entry::terminal(
                manifold_integrator::environment::var("TERMINAL")
                    .map(|v| v.to_string_lossy().into_owned())
                    .ok_or(std::env::VarError::NotPresent)
                    .ok()
                    .as_deref(),
                manifold_desktop_entry::installed,
            )
            .ok_or(Unavailable::NotInstalled)?;
            return start(&words, Some(&request.directory));
        }
        let Some(request) = request.payload.downcast_ref::<LaunchApplicationRequest>() else {
            return Err(Unavailable::Failed);
        };
        // Re-read now rather than trusting what was listed (§6.1).
        let desktop = manifold_integrator::environment::var("XDG_CURRENT_DESKTOP")
            .map(|v| v.to_string_lossy().into_owned())
            .ok_or(std::env::VarError::NotPresent)
            .unwrap_or_default();
        let mut entry = manifold_desktop_entry::load(&request.entry, &desktop)
            .ok_or(Unavailable::NotInstalled)?;
        // Found again in the file as it is now, like the rest of the entry.
        if let Some(wanted) = &request.action {
            let action = entry.actions.iter().find(|action| &action.id == wanted);
            entry.command = action.ok_or(Unavailable::NotApplicable)?.command.clone();
        }
        let argv = argv(
            &entry,
            manifold_integrator::environment::var("TERMINAL")
                .map(|v| v.to_string_lossy().into_owned())
                .ok_or(std::env::VarError::NotPresent)
                .ok()
                .as_deref(),
            manifold_desktop_entry::installed,
        )?;
        start(&argv, entry.directory.as_deref().filter(|dir| dir.is_dir()))
    }
}

fn open(path: &std::path::Path) -> Result<Outcome, Unavailable> {
    if !path.exists() {
        return Err(Unavailable::NotApplicable);
    }
    desktop_open(path.as_os_str())
}

/// Opens an address in the default browser, and says which windows are its own
/// so that it can be brought forward: a running browser cannot do that itself.
fn browse(url: &str) -> Result<Outcome, Unavailable> {
    let address = address(url).ok_or(Unavailable::NotApplicable)?;
    // Asked before the browser is started, and not needed to start it.
    let windows = default_browser().map(|entry| window_names(&entry));
    desktop_open(address.as_ref())?;
    Ok(windows.map_or(Outcome::Succeeded, Outcome::ShownIn))
}

/// The address as `xdg-open` takes it. It reads a bare `example.com` as a file
/// name, which a kept bookmark may well be, so one with no scheme is given one.
fn address(url: &str) -> Option<String> {
    const WITHOUT_SLASHES: [&str; 5] = ["about:", "data:", "file:", "magnet:", "mailto:"];
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let has_scheme =
        url.contains("://") || WITHOUT_SLASHES.iter().any(|scheme| url.starts_with(scheme));
    Some(if has_scheme {
        url.to_string()
    } else {
        format!("https://{url}")
    })
}

/// The desktop entry that handles web addresses, such as `firefox.desktop`.
fn default_browser() -> Option<String> {
    let child = manifold_integrator::environment::command("xdg-mime")
        .args(["query", "default", "x-scheme-handler/https"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = manifold_integrator::environment::finish_within(child, LOOKUP).ok()?;
    let entry = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!entry.is_empty()).then_some(entry)
}

/// What a window of that entry may call itself: the entry's name, the last part
/// of a reverse-domain one, and whatever the entry says its windows are.
fn window_names(entry: &str) -> Vec<String> {
    let stem = entry.strip_suffix(".desktop").unwrap_or(entry);
    let mut names = vec![stem.to_string()];
    if let Some((_, last)) = stem.rsplit_once('.') {
        names.push(last.to_string());
    }
    names.extend(
        manifold_desktop_entry::application_dirs()
            .iter()
            .find_map(|dir| manifold_desktop_entry::load(&dir.join(entry), ""))
            .and_then(|entry| entry.window_class),
    );
    names
}

fn desktop_open(target: &std::ffi::OsStr) -> Result<Outcome, Unavailable> {
    manifold_integrator::environment::command("xdg-open")
        .arg(target)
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
            std::io::ErrorKind::NotFound => Unavailable::NotInstalled,
            _ => Unavailable::Failed,
        })
}

fn argv(
    entry: &DesktopEntry,
    preferred_terminal: Option<&str>,
    installed: impl Fn(&str) -> bool,
) -> Result<Vec<String>, Unavailable> {
    if !entry.terminal {
        return Ok(entry.command.clone());
    }
    let mut argv = manifold_desktop_entry::terminal_prefix(preferred_terminal, installed)
        .ok_or(Unavailable::NotInstalled)?;
    argv.extend(entry.command.iter().cloned());
    Ok(argv)
}

/// The child gets its own process group and no inherited streams, so it
/// outlives the launcher and anything that signals the launcher's group.
fn start(argv: &[String], directory: Option<&std::path::Path>) -> Result<Outcome, Unavailable> {
    let (program, arguments) = argv.split_first().ok_or(Unavailable::Failed)?;
    let mut command = manifold_integrator::environment::command(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(directory) = directory {
        // A folder that has gone is not one to open somewhere else instead.
        if !directory.is_dir() {
            return Err(Unavailable::NotApplicable);
        }
        command.current_dir(directory);
    }
    // A program that is not there is knowable now (§11.5).
    match command.spawn() {
        Ok(child) => {
            manifold_integrator::environment::detached(child);
            Ok(Outcome::Succeeded)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(Unavailable::NotInstalled)
        }
        Err(_) => Err(Unavailable::Failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(command: &str, terminal: bool) -> DesktopEntry {
        DesktopEntry {
            actions: Vec::new(),
            icon: None,
            window_class: None,
            path: "/apps/a.desktop".into(),
            name: "A".to_string(),
            generic_name: None,
            keywords: Vec::new(),
            command: vec![command.to_string()],
            terminal,
            directory: None,
        }
    }

    #[test]
    fn terminal_applications_run_inside_a_terminal() {
        let top = entry("top", true);
        assert_eq!(
            argv(&top, Some("term --title X"), |_| false).unwrap(),
            ["term", "--title", "X", "-e", "top"]
        );
        assert_eq!(
            argv(&top, None, |program| program == "foot").unwrap(),
            ["foot", "top"]
        );
        assert_eq!(argv(&top, None, |_| false), Err(Unavailable::NotInstalled));
    }

    #[test]
    fn an_address_without_a_scheme_is_not_taken_for_a_file() {
        assert_eq!(
            address("example.com/a"),
            Some("https://example.com/a".into())
        );
        assert_eq!(
            address("localhost:8080"),
            Some("https://localhost:8080".into())
        );
        assert_eq!(address("http://a.example"), Some("http://a.example".into()));
        assert_eq!(
            address("mailto:a@b.example"),
            Some("mailto:a@b.example".into())
        );
        assert_eq!(address("-h"), Some("https://-h".into()), "never an option");
        assert_eq!(address("  "), None);
    }

    #[test]
    fn a_browser_window_is_known_by_more_than_one_name() {
        assert_eq!(
            window_names("org.example.nonesuch.desktop"),
            ["org.example.nonesuch", "nonesuch"]
        );
    }

    #[test]
    fn a_missing_program_is_reported_not_installed() {
        let missing = entry("/no/such/program", false);
        assert_eq!(
            start(&missing.command, None),
            Err(Unavailable::NotInstalled)
        );
    }

    #[test]
    fn a_program_starts_in_the_directory_given_or_not_at_all() {
        let directory = std::env::temp_dir().join(format!("manifold-term-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let words = ["sh", "-c", "pwd -P > here"].map(String::from);
        assert_eq!(start(&words, Some(&directory)), Ok(Outcome::Succeeded));
        let here = directory.join("here");
        let written = || std::fs::read_to_string(&here).unwrap_or_default();
        for _ in 0..500 {
            if written().ends_with('\n') {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            written().trim_end(),
            directory.canonicalize().unwrap().to_str().unwrap()
        );
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(
            start(&words, Some(&directory)),
            Err(Unavailable::NotApplicable)
        );
    }
}
