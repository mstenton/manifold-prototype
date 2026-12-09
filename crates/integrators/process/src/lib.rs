//! Starting programs (§4, §5.1): applications, and whatever the desktop opens
//! a file with.

use std::{
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

use manifold_desktop_entry::DesktopEntry;
use manifold_integrator::Integrator;
use manifold_protocols::{LaunchApplicationRequest, OpenPathRequest};
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

pub struct ProcessIntegrator;

impl Integrator for ProcessIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("application-launch".into()),
            RequestKind("path-open".into()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<OpenPathRequest>() {
            return open(&request.path);
        }
        let Some(request) = request.payload.downcast_ref::<LaunchApplicationRequest>() else {
            return Err(Unavailable::Failed);
        };
        // Re-read now rather than trusting what was listed (§6.1).
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let entry = manifold_desktop_entry::load(&request.entry, &desktop)
            .ok_or(Unavailable::NotInstalled)?;
        let argv = argv(
            &entry,
            std::env::var("TERMINAL").ok().as_deref(),
            manifold_desktop_entry::installed,
        )?;
        spawn(&entry, &argv)
    }
}

fn open(path: &std::path::Path) -> Result<Outcome, Unavailable> {
    if !path.exists() {
        return Err(Unavailable::NotApplicable);
    }
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| Outcome::Succeeded)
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
fn spawn(entry: &DesktopEntry, argv: &[String]) -> Result<Outcome, Unavailable> {
    let (program, arguments) = argv.split_first().ok_or(Unavailable::Failed)?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(directory) = entry.directory.as_ref().filter(|dir| dir.is_dir()) {
        command.current_dir(directory);
    }
    // A program that is not there is knowable now (§11.5).
    match command.spawn() {
        Ok(_) => Ok(Outcome::Succeeded),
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
            spawn(&missing, &missing.command),
            Err(Unavailable::NotInstalled)
        );
    }
}
