//! The Wayland clipboard and keyboard (§4, §5.1): `wl-copy` to hold text,
//! `wtype` to type it.

use std::{
    io::{ErrorKind, Write},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
};

use manifold_integrator::Integrator;
use manifold_protocols::{CopyTextRequest, InsertTextRequest};
use manifold_vocab::{InvocationRequest, Outcome, RequestKind, Unavailable};

/// How long the typist waits for the launcher to be gone and the previous
/// window to have the keyboard back. Nothing reports that moment.
const FOCUS_DELAY_SECONDS: &str = "0.15";
/// Typing is for snippets. More than this fits the pipe to the typist no
/// longer, and is something to paste.
const MOST_TYPED_BYTES: usize = 32 * 1024;

pub struct ClipboardIntegrator {
    copy: String,
    typist: String,
}

impl Default for ClipboardIntegrator {
    fn default() -> Self {
        Self {
            copy: "wl-copy".to_string(),
            typist: "wtype".to_string(),
        }
    }
}

fn unavailable(error: std::io::Error) -> Unavailable {
    match error.kind() {
        ErrorKind::NotFound => Unavailable::NotInstalled,
        _ => Unavailable::Failed,
    }
}

/// Hands `bytes` to a child's standard input and closes it.
fn feed(child: &mut Child, bytes: &[u8]) -> Result<(), Unavailable> {
    child
        .stdin
        .take()
        .ok_or(Unavailable::Failed)?
        .write_all(bytes)
        .map_err(unavailable)
}

impl ClipboardIntegrator {
    fn copy(&self, bytes: &[u8]) -> Result<Outcome, Unavailable> {
        // `wl-copy` returns once a background copy of itself holds the
        // selection, so waiting here is short and tells us whether it worked.
        let mut child = Command::new(&self.copy)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(unavailable)?;
        feed(&mut child, bytes)?;
        match child.wait() {
            Ok(status) if status.success() => Ok(Outcome::Succeeded),
            _ => Err(Unavailable::Failed),
        }
    }

    /// Detached, because the text can only land after this process has exited.
    /// It goes through a pipe, never the argument list other users can read.
    fn insert(&self, bytes: &[u8]) -> Result<Outcome, Unavailable> {
        if bytes.len() > MOST_TYPED_BYTES {
            return Err(Unavailable::NotApplicable);
        }
        let found = Command::new("sh")
            .args(["-c", "command -v \"$1\"", "sh", &self.typist])
            .stdout(Stdio::null())
            .status()
            .map_err(unavailable)?;
        if !found.success() {
            return Err(Unavailable::NotInstalled);
        }
        let mut child = Command::new("sh")
            .args([
                "-c",
                "sleep \"$1\"; exec \"$2\" -",
                "sh",
                FOCUS_DELAY_SECONDS,
                &self.typist,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(unavailable)?;
        feed(&mut child, bytes)?;
        Ok(Outcome::Succeeded)
    }
}

impl Integrator for ClipboardIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("text-copy".into()),
            RequestKind("text-insert".into()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<CopyTextRequest>() {
            return self.copy(request.text.as_bytes());
        }
        if let Some(request) = request.payload.downcast_ref::<InsertTextRequest>() {
            return self.insert(request.text.as_bytes());
        }
        Err(Unavailable::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_tool_is_reported_not_installed() {
        let absent = ClipboardIntegrator {
            copy: "/no/such/copy".to_string(),
            typist: "/no/such/typist".to_string(),
        };
        assert_eq!(absent.copy(b"x"), Err(Unavailable::NotInstalled));
        assert_eq!(absent.insert(b"x"), Err(Unavailable::NotInstalled));
    }
}
