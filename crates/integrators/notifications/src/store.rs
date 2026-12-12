//! The history: bounded, newest first, sealed on disk.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;

use manifold_protocols::{Notification, Urgency};
use serde::{Deserialize, Serialize};

use crate::vault::{self, Vault};

/// How many are kept. Fixed: a longer history is a longer record of what the
/// user was told, and this is a place to act on the last few things.
pub const CAPACITY: usize = 50;
/// How long one is kept, in seconds. Seven days.
pub const MAX_AGE: u64 = 7 * 24 * 60 * 60;
/// How long a toast shows when its sender does not say, in milliseconds.
pub const DEFAULT_TOAST_MS: u64 = 5_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub urgency: u8,
    pub actions: Vec<(String, String)>,
    pub received: u64,
    /// When the toast ends, in milliseconds since the epoch. `None` with
    /// `toast` set is sticky: critical, or a sender that asked for no timeout.
    pub toast_until: Option<u64>,
    pub toast: bool,
    /// A copy of the sender's picture that the Integrator made (image.rs).
    #[serde(default)]
    pub image: Option<PathBuf>,
}

impl Record {
    pub fn public(&self) -> Notification {
        Notification {
            id: self.id,
            app: self.app.clone(),
            summary: self.summary.clone(),
            body: self.body.clone(),
            urgency: match self.urgency {
                0 => Urgency::Low,
                2 => Urgency::Critical,
                _ => Urgency::Normal,
            },
            actions: self.actions.clone(),
            received: self.received,
            toast: self.toast,
            image: self.image.clone(),
        }
    }
}

/// What a sender gave, before the history decides the rest.
pub struct Incoming {
    pub app: String,
    pub replaces: u32,
    pub summary: String,
    pub body: String,
    pub urgency: u8,
    pub actions: Vec<(String, String)>,
    /// As the sender said: -1 for the server's default, 0 for never.
    pub timeout_ms: i32,
    /// The Integrator's copy of the picture, if it accepted one.
    pub image: Option<PathBuf>,
}

pub struct History {
    /// Newest first.
    records: VecDeque<Record>,
    next_id: u32,
    file: Option<(PathBuf, Box<dyn Vault>)>,
}

impl History {
    /// No file: kept in memory only.
    pub fn in_memory() -> Self {
        Self {
            records: VecDeque::new(),
            next_id: 1,
            file: None,
        }
    }

    /// Opens what was sealed at `path`. A file that cannot be opened (a key
    /// from a login that has ended, a file that was changed, a file that is not
    /// one of ours) is not an error and is not kept: the history begins empty
    /// and the next save replaces it.
    pub fn at(path: PathBuf, vault: Box<dyn Vault>, now: u64) -> Self {
        let mut history = Self::in_memory();
        if let Ok(key) = vault.key()
            && let Ok(sealed) = std::fs::read(&path)
            && let Some(plain) = vault::open(&key, &sealed)
            && let Ok(records) = serde_json::from_slice::<Vec<Record>>(&plain)
        {
            history.records = records.into();
            // Nothing is on screen at the start of a daemon.
            for record in &mut history.records {
                record.toast = false;
                record.toast_until = None;
            }
            history.next_id = history.records.iter().map(|r| r.id).max().unwrap_or(0) + 1;
            history.prune(now);
        }
        history.file = Some((path, vault));
        history
    }

    /// The pictures the records name.
    pub fn images(&self) -> Vec<PathBuf> {
        self.records
            .iter()
            .filter_map(|r| r.image.clone())
            .collect()
    }

    pub fn list(&self) -> Vec<Notification> {
        self.records.iter().map(Record::public).collect()
    }

    pub fn get(&self, id: u32) -> Option<&Record> {
        self.records.iter().find(|r| r.id == id)
    }

    /// Adds one, or replaces the one it names, which keeps its place in the
    /// history's order and takes the new text. Returns its id.
    pub fn insert(&mut self, incoming: Incoming, now_ms: u64) -> u32 {
        let toast_until = match (incoming.urgency, incoming.timeout_ms) {
            (2, _) | (_, 0) => None,
            (_, ms) if ms < 0 => Some(now_ms + DEFAULT_TOAST_MS),
            (_, ms) => Some(now_ms + ms as u64),
        };
        let replaced = (incoming.replaces != 0 && self.get(incoming.replaces).is_some())
            .then_some(incoming.replaces);
        let id = replaced.unwrap_or_else(|| {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1).max(1);
            id
        });
        let record = Record {
            id,
            app: incoming.app,
            summary: incoming.summary,
            body: incoming.body,
            urgency: incoming.urgency.min(2),
            actions: incoming.actions,
            received: now_ms / 1000,
            toast_until,
            toast: true,
            image: incoming.image,
        };
        match replaced.and_then(|id| self.records.iter().position(|r| r.id == id)) {
            Some(place) => self.records[place] = record,
            None => self.records.push_front(record),
        }
        self.prune(now_ms / 1000);
        self.save();
        id
    }

    /// Removes one. Whether it was there.
    pub fn dismiss(&mut self, id: u32) -> bool {
        let before = self.records.len();
        self.records.retain(|r| r.id != id);
        let was = self.records.len() != before;
        if was {
            self.save();
        }
        was
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.save();
    }

    /// Ends the toasts whose time has come, returning their ids. A toast ends
    /// and the notification stays in the history.
    pub fn expire_toasts(&mut self, now_ms: u64) -> Vec<u32> {
        let mut ended = Vec::new();
        for record in &mut self.records {
            if record.toast && record.toast_until.is_some_and(|until| until <= now_ms) {
                record.toast = false;
                record.toast_until = None;
                ended.push(record.id);
            }
        }
        if !ended.is_empty() {
            self.save();
        }
        ended
    }

    /// Ends one toast now, as the user choosing to dismiss it from the screen.
    pub fn end_toast(&mut self, id: u32) -> bool {
        match self.records.iter_mut().find(|r| r.id == id && r.toast) {
            Some(record) => {
                record.toast = false;
                record.toast_until = None;
                self.save();
                true
            }
            None => false,
        }
    }

    /// When the next toast ends, if one is timed.
    pub fn next_expiry(&self) -> Option<u64> {
        self.records
            .iter()
            .filter(|r| r.toast)
            .filter_map(|r| r.toast_until)
            .min()
    }

    fn prune(&mut self, now: u64) {
        self.records
            .retain(|r| now.saturating_sub(r.received) <= MAX_AGE);
        self.records.truncate(CAPACITY);
    }

    /// Seals the history to its file. A history that cannot be sealed is not
    /// written in the clear instead: it stays in memory and says so.
    fn save(&self) {
        let Some((path, vault)) = &self.file else {
            return;
        };
        let result = (|| -> io::Result<()> {
            let key = vault.key()?;
            let plain = serde_json::to_vec(&self.records).map_err(io::Error::other)?;
            let sealed = vault::seal(&key, &plain)?;
            if let Some(dir) = path.parent() {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)?;
            }
            // Written beside and renamed over, so a crash leaves the old one.
            let beside = path.with_extension("new");
            {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&beside)?;
                file.write_all(&sealed)?;
            }
            std::fs::rename(beside, path)
        })();
        if let Err(error) = result {
            eprintln!("manifold notifications: history not saved: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::KEY_LEN;

    struct Fixed([u8; KEY_LEN]);
    impl Vault for Fixed {
        fn key(&self) -> io::Result<[u8; KEY_LEN]> {
            Ok(self.0)
        }
    }

    fn said(summary: &str) -> Incoming {
        Incoming {
            app: "app".into(),
            replaces: 0,
            summary: summary.into(),
            body: String::new(),
            urgency: 1,
            actions: Vec::new(),
            timeout_ms: -1,
            image: None,
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("manifold-notif-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("notifications")
    }

    #[test]
    fn newest_first_and_a_replacement_keeps_its_place() {
        let mut history = History::in_memory();
        let first = history.insert(said("one"), 1_000_000);
        history.insert(said("two"), 1_001_000);
        let mut again = said("one, again");
        again.replaces = first;
        assert_eq!(history.insert(again, 1_002_000), first);
        let summaries: Vec<_> = history.list().into_iter().map(|n| n.summary).collect();
        assert_eq!(summaries, ["two", "one, again"]);
    }

    #[test]
    fn a_replacement_of_something_not_there_is_a_new_one() {
        let mut history = History::in_memory();
        let mut odd = said("x");
        odd.replaces = 99;
        let id = history.insert(odd, 1_000_000);
        assert_ne!(id, 99);
        assert_eq!(history.list().len(), 1);
    }

    #[test]
    fn it_holds_the_last_fifty_and_nothing_older_than_a_week() {
        let mut history = History::in_memory();
        for n in 0..60u64 {
            history.insert(said(&format!("n{n}")), 1_000_000_000 + n * 1000);
        }
        assert_eq!(history.list().len(), CAPACITY);
        assert_eq!(history.list()[0].summary, "n59");
        // A week and a second later, the next one finds the rest too old.
        history.insert(said("late"), 1_000_000_000 + (MAX_AGE + 1_000) * 1000);
        assert_eq!(history.list().len(), 1);
    }

    #[test]
    fn a_toast_ends_when_its_time_comes_and_stays_in_the_history() {
        let mut history = History::in_memory();
        let id = history.insert(said("brief"), 10_000);
        assert!(history.list()[0].toast);
        assert_eq!(history.next_expiry(), Some(10_000 + DEFAULT_TOAST_MS));
        assert!(
            history
                .expire_toasts(10_000 + DEFAULT_TOAST_MS - 1)
                .is_empty()
        );
        assert_eq!(history.expire_toasts(10_000 + DEFAULT_TOAST_MS), [id]);
        assert!(!history.list()[0].toast);
        assert_eq!(history.list().len(), 1);
    }

    #[test]
    fn a_critical_one_and_one_that_asked_for_no_timeout_do_not_end_by_themselves() {
        let mut history = History::in_memory();
        let mut critical = said("disk full");
        critical.urgency = 2;
        history.insert(critical, 1_000);
        let mut sticky = said("sticky");
        sticky.timeout_ms = 0;
        history.insert(sticky, 1_000);
        assert_eq!(history.next_expiry(), None);
        assert!(history.expire_toasts(u64::MAX).is_empty());
    }

    #[test]
    fn dismissing_removes_it() {
        let mut history = History::in_memory();
        let id = history.insert(said("x"), 1_000);
        assert!(history.dismiss(id));
        assert!(!history.dismiss(id));
        assert!(history.list().is_empty());
    }

    #[test]
    fn it_comes_back_after_a_restart_with_nothing_on_screen() {
        let path = temp("restart");
        let mut history = History::at(path.clone(), Box::new(Fixed([1; KEY_LEN])), 5);
        history.insert(said("kept"), 5_000);
        drop(history);
        let history = History::at(path.clone(), Box::new(Fixed([1; KEY_LEN])), 6);
        let list = history.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].summary, "kept");
        assert!(!list[0].toast, "an old toast is not shown again");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_file_holds_no_readable_text_and_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp("sealed");
        let mut history = History::at(path.clone(), Box::new(Fixed([1; KEY_LEN])), 5);
        let mut secret = said("Your code is 481516");
        secret.body = "do not share".into();
        history.insert(secret, 5_000);
        let bytes = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("481516") && !text.contains("do not share") && !text.contains("summary")
        );
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_history_sealed_under_a_key_that_is_gone_is_dropped_not_read() {
        let path = temp("gone");
        let mut history = History::at(path.clone(), Box::new(Fixed([1; KEY_LEN])), 5);
        history.insert(said("old login"), 5_000);
        drop(history);
        // The next login has a different key.
        let mut history = History::at(path.clone(), Box::new(Fixed([2; KEY_LEN])), 6);
        assert!(history.list().is_empty());
        history.insert(said("new login"), 6_000);
        let reopened = History::at(path.clone(), Box::new(Fixed([2; KEY_LEN])), 7);
        assert_eq!(
            reopened.list().len(),
            1,
            "and the file is the new login's now"
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_that_is_not_ours_begins_an_empty_history() {
        let path = temp("junk");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"not sealed at all").unwrap();
        let history = History::at(path.clone(), Box::new(Fixed([1; KEY_LEN])), 5);
        assert!(history.list().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
