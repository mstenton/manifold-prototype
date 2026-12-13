//! Starting programs (§4, §5.1): applications, terminals, and whatever the
//! desktop opens a file with.

use std::{os::unix::process::CommandExt, process::Stdio};

use manifold_desktop_entry::DesktopEntry;
use manifold_integrator::Integrator;
use manifold_protocols::{LaunchApplicationRequest, OpenPathRequest, OpenTerminalRequest};
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

pub struct ProcessIntegrator;

impl Integrator for ProcessIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("application-launch".into()),
            RequestKind("path-open".into()),
            RequestKind("terminal-open".into()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<OpenPathRequest>() {
            return open(&request.path);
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
    manifold_integrator::environment::command("xdg-open")
        .arg(path)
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
