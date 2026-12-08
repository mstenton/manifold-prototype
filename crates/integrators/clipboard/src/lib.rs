//! The Wayland clipboard and keyboard (§4, §5.1): `wl-copy` to hold content,
//! `wtype` to type it, `cliphist` for what was held before.

use std::{
    io::{ErrorKind, Write},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::Mutex,
};

use manifold_integrator::Integrator;
use manifold_protocols::{
    Clipping, ClippingContent, ClippingListRequest, CopyTextRequest, DeleteClippingRequest,
    InsertClippingRequest, InsertTextRequest, RestoreClippingRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

/// How long the typist waits for the launcher to be gone and the previous
/// window to have the keyboard back. Nothing reports that moment.
const FOCUS_DELAY_SECONDS: &str = "0.15";
/// Typing is for snippets. More than this fits the pipe to the typist no
/// longer, and is something to paste.
const MOST_TYPED_BYTES: usize = 32 * 1024;
/// How much of an entry the history lists, and so how much can be searched.
const PREVIEW_CHARACTERS: &str = "200";
/// How the history describes content it cannot show.
const BINARY_PREFIX: &str = "[[ binary data ";

pub struct ClipboardIntegrator {
    copy: Vec<String>,
    typist: String,
    history: Vec<String>,
    /// Read once: a session is short, and this is asked on every keystroke.
    listed: Mutex<Option<Vec<Clipping>>>,
}

impl Default for ClipboardIntegrator {
    fn default() -> Self {
        Self {
            copy: vec!["wl-copy".to_string()],
            typist: "wtype".to_string(),
            history: vec!["cliphist".to_string()],
            listed: Mutex::new(None),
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

fn command(words: &[String]) -> Result<Command, Unavailable> {
    let (program, arguments) = words.split_first().ok_or(Unavailable::Failed)?;
    let mut command = Command::new(program);
    command.args(arguments);
    Ok(command)
}

fn parse_history(listing: &[u8]) -> Vec<Clipping> {
    String::from_utf8_lossy(listing)
        .lines()
        .filter_map(|line| {
            let (id, preview) = line.split_once('\t')?;
            let (preview, content) = match preview.strip_prefix(BINARY_PREFIX) {
                Some(description) => (description.trim_end_matches(" ]]"), ClippingContent::Binary),
                None => (preview, ClippingContent::Text),
            };
            Some(Clipping {
                id: id.to_string(),
                preview: preview.to_string(),
                content,
            })
        })
        .collect()
}

impl ClipboardIntegrator {
    fn list(&self) -> Result<Vec<Clipping>, Unavailable> {
        let mut listed = self.listed.lock().map_err(|_| Unavailable::Failed)?;
        if let Some(entries) = listed.as_ref() {
            return Ok(entries.clone());
        }
        let output = command(&self.history)?
            .args(["-preview-width", PREVIEW_CHARACTERS, "list"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(unavailable)?;
        if !output.status.success() {
            return Err(Unavailable::Failed);
        }
        let entries = parse_history(&output.stdout);
        *listed = Some(entries.clone());
        Ok(entries)
    }

    /// Runs a history subcommand that reads the entry it means from its input.
    fn on_entry(&self, subcommand: &str, id: &str) -> Result<Vec<u8>, Unavailable> {
        let mut child = command(&self.history)?
            .arg(subcommand)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(unavailable)?;
        // The listed form of an entry: its id, a tab, and anything.
        feed(&mut child, format!("{id}\t\n").as_bytes())?;
        let output = child.wait_with_output().map_err(unavailable)?;
        if !output.status.success() {
            return Err(Unavailable::Failed);
        }
        Ok(output.stdout)
    }

    fn delete(&self, id: &str) -> Result<Outcome, Unavailable> {
        self.on_entry("delete", id)?;
        *self.listed.lock().map_err(|_| Unavailable::Failed)? = None;
        Ok(Outcome::SubjectGone)
    }

    fn copy(&self, bytes: &[u8]) -> Result<Outcome, Unavailable> {
        // `wl-copy` returns once a background copy of itself holds the
        // selection, so waiting here is short and tells us whether it worked.
        let mut child = command(&self.copy)?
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
            RequestKind("clipping-list".into()),
            RequestKind("clipping-restore".into()),
            RequestKind("clipping-insert".into()),
            RequestKind("clipping-delete".into()),
        ]
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if !request.payload.is::<ClippingListRequest>() {
            return Err(Unavailable::Failed);
        }
        Ok(SourceResponse {
            payload: Box::new(self.list()?),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<CopyTextRequest>() {
            return self.copy(request.text.as_bytes());
        }
        if let Some(request) = request.payload.downcast_ref::<InsertTextRequest>() {
            return self.insert(request.text.as_bytes());
        }
        if let Some(request) = request.payload.downcast_ref::<RestoreClippingRequest>() {
            return self.copy(&self.on_entry("decode", &request.id)?);
        }
        if let Some(request) = request.payload.downcast_ref::<InsertClippingRequest>() {
            return self.insert(&self.on_entry("decode", &request.id)?);
        }
        if let Some(request) = request.payload.downcast_ref::<DeleteClippingRequest>() {
            return self.delete(&request.id);
        }
        Err(Unavailable::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    /// Stands in for the history: it lists two entries until one is deleted,
    /// and decodes any entry to more than its preview shows.
    fn fake(dir: &PathBuf) -> ClipboardIntegrator {
        std::fs::create_dir_all(dir).unwrap();
        let history = dir.join("history.sh");
        let script = r#"
cd "$(dirname "$0")"
case "$*" in
  *list) [ -e deleted ] || printf '2\tshown\n'; printf '1\t[[ binary data 3 KiB png 4x4 ]]\n' ;;
  decode) read -r id rest; printf 'whole content of %s' "$id" ;;
  delete) read -r id rest; echo "$id" > deleted ;;
esac
"#;
        std::fs::write(&history, script).unwrap();
        ClipboardIntegrator {
            copy: words(&[
                "sh",
                "-c",
                "cat > \"$0\"",
                dir.join("held").to_str().unwrap(),
            ]),
            typist: "/no/such/typist".to_string(),
            history: words(&["sh", history.to_str().unwrap()]),
            listed: Mutex::new(None),
        }
    }

    #[test]
    fn restoring_holds_the_whole_entry_and_deleting_relists() {
        let dir = std::env::temp_dir().join(format!("manifold-clip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let integrator = fake(&dir);

        let entries = integrator.list().unwrap();
        assert_eq!(entries[1].content, ClippingContent::Binary);
        assert_eq!(entries[1].preview, "3 KiB png 4x4");

        let restored = integrator.on_entry("decode", &entries[0].id).unwrap();
        integrator.copy(&restored).unwrap();
        let held = std::fs::read_to_string(dir.join("held")).unwrap();
        assert_eq!(held, "whole content of 2");

        assert_eq!(integrator.delete("2"), Ok(Outcome::SubjectGone));
        assert_eq!(integrator.list().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_tool_is_reported_not_installed() {
        let absent = ClipboardIntegrator {
            copy: words(&["/no/such/copy"]),
            typist: "/no/such/typist".to_string(),
            history: words(&["/no/such/history"]),
            listed: Mutex::new(None),
        };
        assert_eq!(absent.copy(b"x"), Err(Unavailable::NotInstalled));
        assert_eq!(absent.insert(b"x"), Err(Unavailable::NotInstalled));
        assert_eq!(absent.list(), Err(Unavailable::NotInstalled));
    }
}
