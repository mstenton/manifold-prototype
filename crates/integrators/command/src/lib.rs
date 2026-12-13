//! Starting a program the user defined in their config (§5.1).
//!
//! It starts the program it is given, as given: no shell, no expansion, standard
//! input closed, in a process group of its own so that closing the launcher does
//! not take it down. Its output is discarded unless the user's file asked for it
//! to be copied or shown, in which case it is waited for, within the usual
//! deadline, and its standard output read as plain text up to [`MOST_SAID`].
//! What the program is, and what it is called with, was fixed by the user's file
//! and by the Adapter that filled in the placeholders; this crate cannot choose
//! a program, only start the one named.

use std::{
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

use manifold_integrator::{Integrator, environment::finish};
use manifold_protocols::{AfterRun, RunCommandRequest};
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

/// The most output that is copied or shown. More is a failure and not a
/// truncation: half of what was asked for would be pasted as if it were all.
pub const MOST_SAID: usize = 64 * 1024;

/// The most of it a notification is given.
const MOST_SHOWN: usize = 2000;

pub struct CommandIntegrator;

fn reason(error: std::io::Error) -> Unavailable {
    match error.kind() {
        std::io::ErrorKind::NotFound => Unavailable::NotInstalled,
        std::io::ErrorKind::TimedOut => Unavailable::TimedOut,
        _ => Unavailable::Failed,
    }
}

/// What a program run for its answer printed, without its last newline. It
/// failing, or printing too much or something that is not text, is a failure.
fn answer(command: &mut Command) -> Result<String, Unavailable> {
    let done = command
        .stdout(Stdio::piped())
        .spawn()
        .and_then(finish)
        .map_err(reason)?;
    if !done.status.success() || done.stdout.len() > MOST_SAID {
        return Err(Unavailable::Failed);
    }
    let mut text = String::from_utf8(done.stdout).map_err(|_| Unavailable::Failed)?;
    if text.ends_with('\n') {
        text.pop();
    }
    Ok(text)
}

/// Shown as a notification, which is the passive feedback there is. Marked
/// transient: it is an answer to read and not something that happened.
fn show(title: &str, text: &str) -> Result<Outcome, Unavailable> {
    let shown: String = text.chars().take(MOST_SHOWN).collect();
    manifold_integrator::environment::command("notify-send")
        .args(["--app-name=Manifold", "--transient", "--", title, &shown])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|child| {
            manifold_integrator::environment::detached(child);
            Outcome::Succeeded
        })
        .map_err(reason)
}

impl Integrator for CommandIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("command-run".into())]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let Some(request) = request.payload.downcast_ref::<RunCommandRequest>() else {
            return Err(Unavailable::Failed);
        };
        let Some((program, arguments)) = request.argv.split_first() else {
            return Err(Unavailable::Failed);
        };
        let mut command = manifold_integrator::environment::command(program);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        match &request.then {
            AfterRun::Nothing => command
                .stdout(Stdio::null())
                .spawn()
                .map(|child| {
                    manifold_integrator::environment::detached(child);
                    Outcome::Succeeded
                })
                .map_err(reason),
            // Nothing printed is nothing to copy, and not a failure (§11.5).
            AfterRun::Copy => answer(&mut command).map(|text| match text.is_empty() {
                true => Outcome::Succeeded,
                false => Outcome::Copy(text),
            }),
            AfterRun::Show { title } => answer(&mut command).and_then(|text| show(title, &text)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn run(argv: &[&str]) -> Result<Outcome, Unavailable> {
        CommandIntegrator.invoke(&InvocationRequest {
            kind: RequestKind("command-run".into()),
            payload: Box::new(RunCommandRequest {
                argv: argv.iter().map(OsString::from).collect(),
                then: AfterRun::Nothing,
            }),
        })
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("manifold-command-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn appears(path: &std::path::Path) -> bool {
        (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            path.exists()
        })
    }

    #[test]
    fn it_starts_the_program_with_its_arguments() {
        let dir = scratch("starts");
        let made = dir.join("made");
        assert_eq!(
            run(&["touch", made.to_str().unwrap()]),
            Ok(Outcome::Succeeded)
        );
        assert!(appears(&made));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_full_of_shell_syntax_is_one_argument_and_nothing_is_run() {
        // If anything parsed this, `; touch ...` would run. It is one file name.
        let dir = scratch("shell");
        let odd = dir.join("a b; touch pwned $(touch pwned) `touch pwned`");
        assert_eq!(
            run(&["touch", odd.to_str().unwrap()]),
            Ok(Outcome::Succeeded)
        );
        assert!(appears(&odd), "the odd name was created as one file");
        assert!(!dir.join("pwned").exists(), "nothing in it was interpreted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_that_is_not_there_is_not_installed() {
        assert_eq!(
            run(&["manifold-no-such-program-anywhere"]),
            Err(Unavailable::NotInstalled)
        );
    }

    #[test]
    fn nothing_to_run_is_a_failure_not_a_panic() {
        assert_eq!(run(&[]), Err(Unavailable::Failed));
    }

    #[test]
    fn a_request_it_does_not_know_is_a_failure() {
        let request = InvocationRequest {
            kind: RequestKind("command-run".into()),
            payload: Box::new(42_u32),
        };
        assert_eq!(CommandIntegrator.invoke(&request), Err(Unavailable::Failed));
    }

    fn ask(script: &str) -> Result<Outcome, Unavailable> {
        CommandIntegrator.invoke(&InvocationRequest {
            kind: RequestKind("command-run".into()),
            payload: Box::new(RunCommandRequest {
                argv: ["sh", "-c", script].map(OsString::from).to_vec(),
                then: AfterRun::Copy,
            }),
        })
    }

    #[test]
    fn what_a_command_prints_is_copied_only_if_it_succeeded_and_fits() {
        assert_eq!(
            ask("echo one; echo two"),
            Ok(Outcome::Copy("one\ntwo".into()))
        );
        assert_eq!(ask("true"), Ok(Outcome::Succeeded), "nothing to copy");
        assert_eq!(ask("echo half; exit 3"), Err(Unavailable::Failed));
        assert_eq!(ask("head -c 100000 /dev/zero"), Err(Unavailable::Failed));
    }
}
