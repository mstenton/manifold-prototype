//! One launcher at a time. A key pressed again closes what it opened, and a
//! different one replaces it.
//!
//! The record is a locked file holding the holder's process id and what it was
//! asked to be. The lock is the kernel's, so it goes when the process does,
//! however that happens, and a leftover file blocks nothing.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    thread,
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process};

const RETRY: Duration = Duration::from_millis(5);
const ATTEMPTS: u32 = 100;

pub enum Claim {
    /// This process is the launcher for as long as it holds the file.
    Ours(File),
    /// The same launcher was open and has been told to go.
    Closed,
}

/// `invocation` is what this launcher was asked to be. Without one, it never
/// closes by being asked for again: a script piping in choices expects them
/// shown.
pub fn claim(path: &Path, invocation: Option<&str>) -> io::Result<Claim> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    for _ in 0..ATTEMPTS {
        if file.try_lock().is_ok() {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            let id = std::process::id();
            write!(file, "{id}\n{}\n", invocation.unwrap_or_default())?;
            return Ok(Claim::Ours(file));
        }
        let mut record = String::new();
        file.seek(SeekFrom::Start(0))?;
        file.read_to_string(&mut record)?;
        // Half written, the holder has only just taken the lock: look again.
        if let Some((id, theirs)) = record
            .strip_suffix('\n')
            .and_then(|record| record.split_once('\n'))
            && let Some(holder) = id.parse().ok().and_then(Pid::from_raw)
        {
            // Failing means it has already gone, which is what was wanted.
            let _ = kill_process(holder, Signal::TERM);
            if invocation == Some(theirs) {
                return Ok(Claim::Closed);
            }
        }
        thread::sleep(RETRY);
    }
    Err(io::ErrorKind::TimedOut.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::process::ExitStatusExt,
        path::PathBuf,
        process::{Child, Command},
    };

    /// A process holding the lock, recorded as a launcher would record itself.
    fn holder(name: &str, invocation: &str) -> (PathBuf, Child) {
        let path = std::env::temp_dir().join(format!("manifold-{name}-{}", std::process::id()));
        File::create(&path).unwrap();
        let child = Command::new("flock")
            .arg("--no-fork")
            .arg(&path)
            .args(["sleep", "10"])
            .spawn()
            .unwrap();
        while File::open(&path).unwrap().try_lock().is_ok() {
            thread::sleep(RETRY);
        }
        std::fs::write(&path, format!("{}\n{invocation}\n", child.id())).unwrap();
        (path, child)
    }

    #[test]
    fn asking_for_the_open_launcher_again_closes_it() {
        let (path, mut child) = holder("toggle", "apps");
        assert!(matches!(claim(&path, Some("apps")), Ok(Claim::Closed)));
        assert_eq!(child.wait().unwrap().signal(), Some(15));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn asking_for_a_different_one_replaces_it() {
        let (path, mut child) = holder("replace", "apps");
        assert!(matches!(claim(&path, Some("emoji")), Ok(Claim::Ours(_))));
        assert_eq!(child.wait().unwrap().signal(), Some(15));
        let record = std::fs::read_to_string(&path).unwrap();
        assert_eq!(record, format!("{}\nemoji\n", std::process::id()));
        std::fs::remove_file(path).unwrap();
    }
}
