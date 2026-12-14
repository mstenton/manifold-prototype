//! The Wayland clipboard and keyboard (§4, §5.1): `wl-copy` to hold content,
//! `wtype` to type it, `cliphist` for what was held before.

use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::{fs::DirBuilderExt, fs::OpenOptionsExt, process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Mutex,
};

use manifold_integrator::Integrator;
use manifold_integrator::environment::finish;
use manifold_protocols::{
    Clipping, ClippingContent, ClippingListRequest, DeleteClippingRequest, InsertClippingRequest,
    InsertTextRequest, RestoreClippingRequest, SearchClippingRequest, search_url,
};
use manifold_vocab::{
    CopyTextRequest, InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse,
    Unavailable,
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
/// How many of the newest pictures are decoded to be shown. Each is a spawn
/// and a file, and the rest are as findable by their description.
const PICTURES_SHOWN: usize = 6;
/// Only the first part of a picture's description tells what it is, and a
/// picture is only shown when it says so.
const PICTURE_FORMATS: [&str; 5] = ["png", "jpeg", "gif", "bmp", "webp"];

pub struct ClipboardIntegrator {
    copy: Vec<String>,
    typist: String,
    history: Vec<String>,
    /// Where pictures are held to be shown: private, and gone with the login.
    pictures: PathBuf,
    /// Read once: a session is short, and this is asked on every keystroke.
    listed: Mutex<Option<Vec<Clipping>>>,
}

impl Default for ClipboardIntegrator {
    fn default() -> Self {
        Self {
            copy: vec!["wl-copy".to_string()],
            typist: "wtype".to_string(),
            history: vec!["cliphist".to_string()],
            pictures: pictures_directory(),
            listed: Mutex::new(None),
        }
    }
}

/// The runtime directory is memory, owned by the person and cleared when they
/// log out, which is as long as a copied picture should be left lying about.
fn pictures_directory() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("manifold-clipboard")
}

/// Whether the history's description of binary content (`709 KiB png
/// 1113x773`) is one a picture is shown for.
fn is_picture(description: &str) -> bool {
    description
        .split_whitespace()
        .nth(2)
        .is_some_and(|format| PICTURE_FORMATS.contains(&format))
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
    let mut command = manifold_integrator::environment::command(program);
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
                picture: None,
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
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .and_then(finish)
            .map_err(unavailable)?;
        if !output.status.success() {
            return Err(Unavailable::Failed);
        }
        let mut entries = parse_history(&output.stdout);
        self.hold_pictures(&mut entries);
        *listed = Some(entries.clone());
        Ok(entries)
    }

    fn picture_file(&self, id: &str) -> PathBuf {
        self.pictures.join(format!("{id}.img"))
    }

    /// Decodes the newest pictures to files, and removes the files of entries
    /// that are no longer in the history. A picture that cannot be held is
    /// shown as its description, as it was.
    fn hold_pictures(&self, entries: &mut [Clipping]) {
        if fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.pictures)
            .is_err()
        {
            return;
        }
        let kept: Vec<String> = entries
            .iter()
            .map(|entry| format!("{}.img", entry.id))
            .collect();
        for old in fs::read_dir(&self.pictures).into_iter().flatten().flatten() {
            if !kept.contains(&old.file_name().to_string_lossy().into_owned()) {
                let _ = fs::remove_file(old.path());
            }
        }
        for entry in entries
            .iter_mut()
            .filter(|entry| entry.content == ClippingContent::Binary && is_picture(&entry.preview))
            .take(PICTURES_SHOWN)
        {
            let file = self.picture_file(&entry.id);
            if file.exists() || self.write_picture(&entry.id, &file).is_ok() {
                entry.picture = Some(file);
            }
        }
    }

    /// Written whole or not at all, to a file only the person can read.
    fn write_picture(&self, id: &str, file: &PathBuf) -> Result<(), Unavailable> {
        let bytes = self.on_entry("decode", id)?;
        let partial = file.with_extension("part");
        let written = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&partial)
            .and_then(|mut out| out.write_all(&bytes))
            .and_then(|()| fs::rename(&partial, file));
        written.map_err(|_| {
            let _ = fs::remove_file(&partial);
            Unavailable::Failed
        })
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
        let output = finish(child).map_err(unavailable)?;
        if !output.status.success() {
            return Err(Unavailable::Failed);
        }
        Ok(output.stdout)
    }

    fn delete(&self, id: &str) -> Result<Outcome, Unavailable> {
        self.on_entry("delete", id)?;
        let _ = fs::remove_file(self.picture_file(id));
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
        match finish(child) {
            Ok(done) if done.status.success() => Ok(Outcome::Succeeded),
            Ok(_) => Err(Unavailable::Failed),
            Err(error) => Err(unavailable(error)),
        }
    }

    /// Detached, because the text can only land after this process has exited.
    /// It goes through a pipe, never the argument list other users can read.
    fn insert(&self, bytes: &[u8]) -> Result<Outcome, Unavailable> {
        if bytes.len() > MOST_TYPED_BYTES {
            return Err(Unavailable::NotApplicable);
        }
        let found = manifold_integrator::environment::command("sh")
            .args(["-c", "command -v \"$1\"", "sh", &self.typist])
            .stdout(Stdio::null())
            .status()
            .map_err(unavailable)?;
        if !found.success() {
            return Err(Unavailable::NotInstalled);
        }
        let mut child = manifold_integrator::environment::command("sh")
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
        manifold_integrator::environment::detached(child);
        Ok(Outcome::Succeeded)
    }
}

impl Integrator for ClipboardIntegrator {
    fn end_launch(&self) {
        if let Ok(mut listed) = self.listed.lock() {
            *listed = None;
        }
    }

    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("text-copy".into()),
            RequestKind("text-insert".into()),
            RequestKind("clipping-list".into()),
            RequestKind("clipping-restore".into()),
            RequestKind("clipping-insert".into()),
            RequestKind("clipping-delete".into()),
            RequestKind("clipping-search".into()),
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
        if let Some(request) = request.payload.downcast_ref::<SearchClippingRequest>() {
            // Decode only on invocation; the listing carries a shortened
            // preview, and offering the action must not send or read the text.
            let bytes = self.on_entry("decode", &request.id)?;
            let query = std::str::from_utf8(&bytes)
                .map_err(|_| Unavailable::NotApplicable)?
                .trim();
            if query.is_empty() || query.len() > MOST_TYPED_BYTES {
                return Err(Unavailable::NotApplicable);
            }
            return Ok(Outcome::OpenUrl(search_url(&request.template, query)));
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
            pictures: dir.join("pictures"),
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

        let outcome = integrator.invoke(&InvocationRequest {
            kind: RequestKind("clipping-search".into()),
            payload: Box::new(SearchClippingRequest {
                id: entries[0].id.clone(),
                template: "https://example.com/?q={query}".into(),
            }),
        });
        assert_eq!(
            outcome,
            Ok(Outcome::OpenUrl(
                "https://example.com/?q=whole%20content%20of%202".into()
            )),
        );

        assert_eq!(integrator.delete("2"), Ok(Outcome::SubjectGone));
        assert_eq!(integrator.list().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picture_is_held_privately_and_goes_with_its_entry() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("manifold-clip-pic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let integrator = fake(&dir);

        let entries = integrator.list().unwrap();
        let picture = entries[1]
            .picture
            .clone()
            .expect("a png is held to be shown");
        assert_eq!(
            std::fs::read_to_string(&picture).unwrap(),
            "whole content of 1"
        );
        assert_eq!(
            std::fs::metadata(&picture).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&integrator.pictures)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        // Text is not a picture.
        assert!(entries[0].picture.is_none());

        // Deleting the entry takes its file; a file of an entry that is no
        // longer listed is swept on the next listing.
        std::fs::write(integrator.pictures.join("9.img"), "stale").unwrap();
        integrator.delete("2").unwrap();
        let again = integrator.list().unwrap();
        assert!(again[0].picture.is_some());
        assert!(!integrator.pictures.join("9.img").exists());
        integrator.delete("1").unwrap();
        assert!(!picture.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_pictures_the_history_names_a_format_for_are_shown() {
        assert!(is_picture("709 KiB png 1113x773"));
        assert!(is_picture("3 KiB jpeg 4x4"));
        assert!(!is_picture("12 KiB unknown"));
        assert!(!is_picture("3 KiB pdf"));
    }

    #[test]
    fn a_missing_tool_is_reported_not_installed() {
        let absent = ClipboardIntegrator {
            copy: words(&["/no/such/copy"]),
            typist: "/no/such/typist".to_string(),
            history: words(&["/no/such/history"]),
            pictures: PathBuf::from("/no/such/pictures"),
            listed: Mutex::new(None),
        };
        assert_eq!(absent.copy(b"x"), Err(Unavailable::NotInstalled));
        assert_eq!(absent.insert(b"x"), Err(Unavailable::NotInstalled));
        assert_eq!(absent.list(), Err(Unavailable::NotInstalled));
    }
}
