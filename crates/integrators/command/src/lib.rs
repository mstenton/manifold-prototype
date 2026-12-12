//! Starting a program the user defined in their config (§5.1).
//!
//! The only thing this does is start the program it is given, as given: no
//! shell, no expansion, standard input closed and its output discarded, in a
//! process group of its own so that closing the launcher does not take it down.
//! What the program is, and what it is called with, was fixed by the user's file
//! and by the Adapter that filled in the placeholders; this crate cannot choose
//! a program, only start the one named.

use std::{os::unix::process::CommandExt, process::Stdio};

use manifold_integrator::Integrator;
use manifold_protocols::RunCommandRequest;
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

pub struct CommandIntegrator;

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
        manifold_integrator::environment::command(program)
            .args(arguments)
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
}
