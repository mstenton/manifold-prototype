//! The Emacs Integrator (§4, §5.1): speaks to a running daemon through
//! `emacsclient`, asking in Lisp and reading back tab-separated lines.
//!
//! Every question is guarded against prompting: a daemon waiting on a
//! minibuffer answer would hold the launcher until the timeout.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
};

use manifold_integrator::Integrator;
use manifold_protocols::{
    AgendaEntry, AgendaRequest, BufferOperation, BufferRequest, CaptureRequest, CaptureTarget,
    CaptureTargetsRequest, CompleteEntryRequest, EditPathRequest, EditorBuffer, EditorPlace,
    EditorState, EditorStateRequest, ForgetRecentRequest, OpenEditorPlaceRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

/// Seconds a daemon is given to answer.
const PATIENCE: &str = "2";

/// A Lisp function that makes a field one line of plain text. Plain matters:
/// a live buffer's strings carry text properties (fontification), and Emacs
/// prints those as `#("text" 0 4 (face ...))`, which is not a string literal
/// and which `unprint` cannot read.
const CLEAN: &str = r#"(clean (lambda (s) (substring-no-properties (replace-regexp-in-string "[\t\n\r]" " " (or s "")))))"#;

pub struct EmacsIntegrator {
    /// The client program and any arguments that precede every call.
    client: Vec<String>,
    /// What this launch first read, until something here changes it. A
    /// failure is held too: a launch is its own process (§15), and asking
    /// again on every keystroke would spawn the client again to be refused
    /// again.
    state: Mutex<Option<Result<EditorState, Unavailable>>>,
    agenda: Mutex<Option<Result<Vec<AgendaEntry>, Unavailable>>>,
}

impl Default for EmacsIntegrator {
    fn default() -> Self {
        Self::new(vec!["emacsclient".to_string()])
    }
}

/// `text` as a Lisp string literal, so that it is only ever data.
fn lisp(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn lisp_path(path: &Path) -> Result<String, Unavailable> {
    path.to_str().map(lisp).ok_or(Unavailable::NotApplicable)
}

/// Reads the string `emacsclient` printed back into the string it names.
fn unprint(printed: &str) -> Option<String> {
    let inner = printed.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut text = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        text.push(match characters.next()? {
            'n' => '\n',
            't' => '\t',
            other => other,
        });
    }
    Some(text)
}

impl EmacsIntegrator {
    pub fn new(client: Vec<String>) -> Self {
        Self {
            client,
            state: Mutex::default(),
            agenda: Mutex::default(),
        }
    }

    fn run(&self, arguments: &[&str]) -> Result<String, Unavailable> {
        let (program, before) = self.client.split_first().ok_or(Unavailable::NotInstalled)?;
        let output = manifold_integrator::environment::command(program)
            .args(before)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .and_then(manifold_integrator::environment::finish)
            .map_err(|error| match error.kind() {
                ErrorKind::TimedOut => Unavailable::TimedOut,
                ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let complaint = String::from_utf8_lossy(&output.stderr);
        Err(if complaint.contains("socket") {
            Unavailable::NotRunning
        } else {
            Unavailable::Failed
        })
    }

    fn eval(&self, form: &str) -> Result<String, Unavailable> {
        self.run(&["-w", PATIENCE, "-e", form])
    }

    /// Evaluates in a new window, for what is meant to be looked at.
    fn show(&self, form: &str) -> Result<Outcome, Unavailable> {
        self.run(&["-c", "-n", "-e", form])?;
        Ok(Outcome::Succeeded)
    }

    /// The lines of a form that answers with one string.
    fn lines(&self, form: &str) -> Result<Vec<Vec<String>>, Unavailable> {
        let printed = self.eval(form)?;
        Ok(unprint(&printed)
            .ok_or(Unavailable::Failed)?
            .lines()
            .map(|line| line.split('\t').map(str::to_string).collect())
            .collect())
    }

    fn read_state(&self) -> Result<EditorState, Unavailable> {
        let form = format!(
            r#"(let* ({CLEAN} out)
  (dolist (b (buffer-list))
    (let ((name (buffer-name b)) (file (buffer-file-name b)))
      (unless (or (string-prefix-p " " name)
                  (and (string-prefix-p "*" name) (not (equal name "*scratch*"))))
        (push (concat "b\t" (funcall clean name) "\t" (funcall clean file) "\t"
                      (if (and file (buffer-modified-p b)) "1" "0"))
              out))))
  (dolist (f (bound-and-true-p recentf-list))
    (unless (file-remote-p f)
      (let ((full (expand-file-name f)))
        (when (file-regular-p full) (push (concat "r\t" (funcall clean full)) out)))))
  (mapconcat #'identity (nreverse out) "\n"))"#
        );
        let mut state = EditorState::default();
        for fields in self.lines(&form)? {
            match fields.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["b", name, file, unsaved] => state.buffers.push(EditorBuffer {
                    name: name.to_string(),
                    file: (!file.is_empty()).then(|| PathBuf::from(file)),
                    unsaved: unsaved == "1",
                }),
                ["r", path] => state.recent.push(path.into()),
                _ => {}
            }
        }
        Ok(state)
    }

    /// The agenda files, and the default notes file so that what is captured
    /// there is seen again.
    fn read_agenda(&self) -> Result<Vec<AgendaEntry>, Unavailable> {
        let form = format!(
            r#"(progn (require 'org)
  (let* ({CLEAN} out
         (enable-local-variables :safe)
         (files (delete-dups (mapcar #'expand-file-name
                                     (append (org-agenda-files) (list org-default-notes-file))))))
    (dolist (file files)
      (when (file-readable-p file)
        (with-current-buffer (or (find-buffer-visiting file) (find-file-noselect file))
          (when (derived-mode-p 'org-mode)
            (org-with-wide-buffer
             (org-map-entries
              (lambda ()
                (let* ((state (org-get-todo-state))
                       (deadline (org-entry-get nil "DEADLINE"))
                       (date (or deadline (org-entry-get nil "SCHEDULED"))))
                  (when (and (or state date) (not (member state org-done-keywords)))
                    (push (mapconcat
                           clean
                           (list (org-get-heading t t t t) state
                                 (if date (number-to-string (- (org-time-string-to-absolute date) (org-today))) "")
                                 (if deadline "1" "0") file
                                 (number-to-string (line-number-at-pos)))
                           "\t")
                          out))))))))))
    (mapconcat #'identity (nreverse out) "\n")))"#
        );
        Ok(self
            .lines(&form)?
            .into_iter()
            .filter_map(
                |fields| match fields.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                    [title, state, days, deadline, file, line] => Some(AgendaEntry {
                        title: title.to_string(),
                        state: (!state.is_empty()).then(|| state.to_string()),
                        days: days.parse().ok(),
                        deadline: deadline == "1",
                        file: file.into(),
                        line: line.parse().ok()?,
                    }),
                    _ => None,
                },
            )
            .collect())
    }

    fn capture_targets(&self) -> Result<Vec<CaptureTarget>, Unavailable> {
        let form = format!(
            r#"(progn (require 'org)
  (let* ({CLEAN}
         (notes (expand-file-name org-default-notes-file))
         (journal (seq-find (lambda (f) (string-match-p "journal" (file-name-nondirectory f)))
                            (mapcar #'expand-file-name (org-agenda-files)))))
    (concat "task\tTask\t" (funcall clean notes) "\nnote\tNote\t" (funcall clean notes)
            (if journal (concat "\njournal\tJournal\t" (funcall clean journal)) ""))))"#
        );
        Ok(self
            .lines(&form)?
            .into_iter()
            .filter_map(|fields| match &fields[..] {
                [id, label, file] => Some(CaptureTarget {
                    id: id.clone(),
                    label: label.clone(),
                    file: file.into(),
                }),
                _ => None,
            })
            .collect())
    }

    /// Writes through Emacs, so that an open buffer stays the file's truth. A
    /// buffer with unsaved changes is added to and left unsaved.
    fn capture(&self, request: &CaptureRequest) -> Result<Outcome, Unavailable> {
        let target = self
            .capture_targets()?
            .into_iter()
            .find(|target| target.id == request.target)
            .ok_or(Unavailable::NotApplicable)?;
        let journal = target.id == "journal";
        let mut heading = String::from(if journal { "**** " } else { "* " });
        if target.id == "task" {
            heading.push_str("TODO ");
        }
        heading.push_str(&request.title);
        if !request.tags.is_empty() {
            heading.push_str(&format!(" :{}:", request.tags.join(":")));
        }
        heading.push('\n');
        let when = match &request.when {
            Some(when) => format!(
                r#"(insert "SCHEDULED: <" (org-read-date nil nil {}) ">\n")"#,
                lisp(match when.as_str() {
                    "today" => "+0d",
                    "tomorrow" => "+1d",
                    other => other,
                })
            ),
            None => String::new(),
        };
        let body = if request.body.is_empty() {
            String::new()
        } else {
            // Indented, so that nothing typed can start a heading.
            format!("(insert {})", lisp(&format!("  {}\n", request.body)))
        };
        let place = if journal {
            "(org-datetree-find-date-create (calendar-current-date)) (org-end-of-subtree t t)"
        } else {
            "(goto-char (point-max))"
        };
        let form = format!(
            r#"(progn (require 'org) (require 'org-datetree)
  (let ((enable-local-variables :safe) (file {file}))
    (with-current-buffer (or (find-buffer-visiting file) (find-file-noselect file))
      (unless (derived-mode-p 'org-mode) (org-mode))
      (let ((saved (not (buffer-modified-p))))
        (org-with-wide-buffer
         {place}
         (unless (bolp) (insert "\n"))
         (insert {heading})
         {when}
         {body})
        (when saved (save-buffer))))
    "ok"))"#,
            file = lisp_path(&target.file)?,
            heading = lisp(&heading),
        );
        self.eval(&form)?;
        Ok(Outcome::Succeeded)
    }

    fn complete(&self, request: &CompleteEntryRequest) -> Result<Outcome, Unavailable> {
        let form = format!(
            r#"(progn (require 'org)
  (let ((enable-local-variables :safe) (file {file}) (done "stale"))
    (with-current-buffer (or (find-buffer-visiting file) (find-file-noselect file))
      (let ((saved (not (buffer-modified-p))))
        (org-with-wide-buffer
         (goto-char (point-min))
         (forward-line {before})
         (when (and (org-at-heading-p) (equal (org-get-heading t t t t) {title}))
           (let ((org-log-done (and org-log-done 'time)) (org-todo-log-states nil))
             (org-todo 'done))
           (setq done "ok")))
        (when (and saved (buffer-modified-p)) (save-buffer))))
    done))"#,
            file = lisp_path(&request.file)?,
            before = request.line.saturating_sub(1),
            title = lisp(&request.title),
        );
        self.expect_ok(&form)
    }

    fn expect_ok(&self, form: &str) -> Result<Outcome, Unavailable> {
        match unprint(&self.eval(form)?).as_deref() {
            Some("ok") => Ok(Outcome::Succeeded),
            _ => Err(Unavailable::NotApplicable),
        }
    }

    fn buffer(&self, request: &BufferRequest) -> Result<Outcome, Unavailable> {
        let name = lisp(&request.name);
        // Asked first: switching to a name that has gone would create it.
        let exists = format!(r#"(if (get-buffer {name}) "ok" "gone")"#);
        self.expect_ok(&exists)?;
        match request.operation {
            BufferOperation::Show => self.show(&format!("(switch-to-buffer {name})")),
            BufferOperation::Save => self.expect_ok(&format!(
                r#"(with-current-buffer {name} (save-buffer) "ok")"#
            )),
            // Never throws work away: unsaved text or a live process stays.
            BufferOperation::Close => self.expect_ok(&format!(
                r#"(let ((b (get-buffer {name})))
  (if (or (get-buffer-process b) (and (buffer-file-name b) (buffer-modified-p b)))
      "busy"
    (kill-buffer b) "ok"))"#
            )),
        }
    }
}

impl Integrator for EmacsIntegrator {
    fn end_launch(&self) {
        if let (Ok(mut state), Ok(mut agenda)) = (self.state.lock(), self.agenda.lock()) {
            *state = None;
            *agenda = None;
        }
    }

    fn serves(&self) -> Vec<RequestKind> {
        [
            "editor-state",
            "agenda-list",
            "capture-targets",
            "capture",
            "agenda-complete",
            "buffer-act",
            "editor-place",
            "recent-forget",
            "path-edit",
        ]
        .map(|kind| RequestKind(kind.into()))
        .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let payload = &request.payload;
        if payload.downcast_ref::<EditorStateRequest>().is_some() {
            let mut held = self.state.lock().map_err(|_| Unavailable::Failed)?;
            return held
                .get_or_insert_with(|| self.read_state())
                .clone()
                .map(|state| SourceResponse {
                    payload: Box::new(state),
                });
        }
        if payload.downcast_ref::<AgendaRequest>().is_some() {
            let mut held = self.agenda.lock().map_err(|_| Unavailable::Failed)?;
            return held
                .get_or_insert_with(|| self.read_agenda())
                .clone()
                .map(|agenda| SourceResponse {
                    payload: Box::new(agenda),
                });
        }
        if payload.downcast_ref::<CaptureTargetsRequest>().is_some() {
            return Ok(SourceResponse {
                payload: Box::new(self.capture_targets()?),
            });
        }
        Err(Unavailable::Failed)
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        // Whatever is done may change what was read.
        if let (Ok(mut state), Ok(mut agenda)) = (self.state.lock(), self.agenda.lock()) {
            *state = None;
            *agenda = None;
        }
        let payload = &request.payload;
        if let Some(request) = payload.downcast_ref::<EditPathRequest>() {
            let path = request.path.to_str().ok_or(Unavailable::NotApplicable)?;
            let line = format!("+{}", request.line.unwrap_or(1));
            // An empty alternate editor starts the daemon if there is none.
            let mut arguments = vec!["-c", "-n", "--alternate-editor="];
            if request.line.is_some() {
                arguments.push(&line);
            }
            arguments.push(path);
            self.run(&arguments)?;
            return Ok(Outcome::Succeeded);
        }
        if let Some(request) = payload.downcast_ref::<BufferRequest>() {
            return self.buffer(request);
        }
        if let Some(request) = payload.downcast_ref::<CaptureRequest>() {
            return self.capture(request);
        }
        if let Some(request) = payload.downcast_ref::<CompleteEntryRequest>() {
            return self.complete(request);
        }
        if let Some(request) = payload.downcast_ref::<OpenEditorPlaceRequest>() {
            return self.show(&match &request.place {
                EditorPlace::Agenda => {
                    r#"(progn (org-agenda nil "a") (delete-other-windows))"#.to_string()
                }
                EditorPlace::Scratch => r#"(switch-to-buffer "*scratch*")"#.to_string(),
                EditorPlace::Directory(path) => format!("(dired {})", lisp_path(path)?),
            });
        }
        let Some(request) = payload.downcast_ref::<ForgetRecentRequest>() else {
            return Err(Unavailable::Failed);
        };
        self.expect_ok(&format!(
            r#"(progn (setq recentf-list
         (seq-remove (lambda (f) (equal (expand-file-name f) {})) recentf-list))
  "ok")"#,
            lisp_path(&request.path)?
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    #[test]
    fn printed_strings_read_back() {
        assert_eq!(
            unprint("\"a\\\"b\\\\c\nd\"\n").as_deref(),
            Some("a\"b\\c\nd")
        );
        assert_eq!(lisp(r#"x") (kill-emacs) ("#), r#""x\") (kill-emacs) (""#);
    }

    /// Runs the real Lisp in a bare batch Emacs against made-up files, so
    /// that nothing of the person's own is read or written.
    /// A client that evaluates the form in a bare batch Emacs.
    fn batch_client(name: &str) -> EmacsIntegrator {
        let root =
            std::env::temp_dir().join(format!("manifold-emacs-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let script = root.join("client");
        fs::write(
            &script,
            "for form; do :; done\nexec emacs -Q --batch --eval \"(prin1 $form)\" 2>/dev/null\n",
        )
        .unwrap();
        EmacsIntegrator::new(vec!["sh".to_string(), script.display().to_string()])
    }

    #[test]
    fn a_field_with_text_properties_prints_as_plain_text() {
        if Command::new("emacs").arg("--version").output().is_err() {
            return;
        }
        let emacs = batch_client("props");
        let form = format!(r#"(let* ({CLEAN}) (funcall clean (propertize "a\tb" 'face 'bold)))"#);
        assert_eq!(unprint(&emacs.eval(&form).unwrap()).as_deref(), Some("a b"));
    }

    #[test]
    fn a_failed_read_is_not_asked_for_again_within_a_launch() {
        let counted =
            std::env::temp_dir().join(format!("manifold-emacs-fail-{}", std::process::id()));
        fs::create_dir_all(&counted).unwrap();
        let script = counted.join("client");
        let log = counted.join("calls");
        fs::write(&script, format!("echo x >> {}\nexit 1\n", log.display())).unwrap();
        let emacs = EmacsIntegrator::new(vec!["sh".to_string(), script.display().to_string()]);
        let ask = || {
            emacs.source(&SourceRequest {
                kind: RequestKind("agenda-list".into()),
                payload: Box::new(AgendaRequest),
            })
        };
        assert!(ask().is_err());
        assert!(ask().is_err());
        assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 1);
    }

    #[test]
    fn captured_entries_are_listed_and_can_be_completed() {
        if Command::new("emacs").arg("--version").output().is_err() {
            return;
        }
        let root = std::env::temp_dir().join(format!("manifold-emacs-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let script = root.join("client");
        let setup = format!(
            "(setq org-default-notes-file {} org-agenda-files (list {}) make-backup-files nil)",
            lisp(root.join("inbox.org").to_str().unwrap()),
            lisp(root.join("journal.org").to_str().unwrap()),
        );
        fs::write(root.join("setup.el"), setup).unwrap();
        fs::write(root.join("journal.org"), "").unwrap();
        // The last argument is the form, as it is for `emacsclient -e`.
        fs::write(
            &script,
            format!(
                "for form; do :; done\nexec emacs -Q --batch -l {}/setup.el --eval \"(progn (require 'org) (prin1 $form))\" 2>/dev/null\n",
                root.display()
            ),
        )
        .unwrap();
        let emacs = EmacsIntegrator::new(vec!["sh".to_string(), script.display().to_string()]);

        let capture = |target: &str, title: &str, when: Option<&str>| {
            emacs.capture(&CaptureRequest {
                target: target.to_string(),
                title: title.to_string(),
                body: "* not a heading".to_string(),
                when: when.map(str::to_string),
                tags: vec!["home".to_string()],
            })
        };
        capture("task", r#"Say "hi" \ bye"#, Some("tomorrow")).unwrap();
        capture("journal", "Wrote a test", None).unwrap();

        let agenda = emacs.read_agenda().unwrap();
        assert_eq!(agenda.len(), 1);
        assert_eq!(agenda[0].title, r#"Say "hi" \ bye"#);
        assert_eq!(agenda[0].days, Some(1));
        assert!(
            fs::read_to_string(root.join("journal.org"))
                .unwrap()
                .contains("**** Wrote a test :home:")
        );
        let done = CompleteEntryRequest {
            file: agenda[0].file.clone(),
            line: agenda[0].line,
            title: agenda[0].title.clone(),
        };
        emacs.complete(&done).unwrap();
        assert_eq!(
            emacs.complete(&CompleteEntryRequest { line: 99, ..done }),
            Err(Unavailable::NotApplicable)
        );
        assert!(emacs.read_agenda().unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
