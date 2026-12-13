//! Where the daemon listens, and who may talk to it.
//!
//! The rules are not settings. The directory is the user's own and closed to
//! everyone else, the socket inside it is the same, and every connection is
//! checked against the user who is running this. There is no key anywhere that
//! relaxes any of it: a daemon that could be told to accept another user would
//! be a daemon that someone could talk into it.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use rustix::process::getuid;

/// `$XDG_RUNTIME_DIR/manifold/daemon.sock`.
pub fn path() -> io::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "XDG_RUNTIME_DIR is not set, so there is nowhere private to put the socket",
            )
        })?;
    Ok(PathBuf::from(runtime).join("manifold/daemon.sock"))
}

/// Makes the socket's directory if it is not there, and refuses one that is not
/// private to this user: not ours, or open to group or others in any way.
pub fn prepare(socket: &Path) -> io::Result<()> {
    let dir = socket.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the socket has no directory")
    })?;
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    check_directory(dir, getuid().as_raw())
}

/// Whether a daemon of this user answers on `socket`, saying nothing to it. A
/// socket unit starts one in answering.
pub fn reachable(socket: &Path) -> io::Result<()> {
    let stream = std::os::unix::net::UnixStream::connect(socket)?;
    match is_me(&stream)? {
        true => Ok(()),
        false => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it belongs to another user",
        )),
    }
}

/// Listens at `socket`, which no one else can reach: the directory is private
/// (checked), and the socket itself is made 0600 on top of that. A socket left
/// by a daemon that died is replaced; one that something answers on is not.
pub fn listen(socket: &Path) -> io::Result<std::os::unix::net::UnixListener> {
    prepare(socket)?;
    if socket.exists() {
        if UnixStream::connect(socket).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "a daemon is already listening there",
            ));
        }
        std::fs::remove_file(socket)?;
    }
    let listener = std::os::unix::net::UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Pure so that it can be tried with a uid that is not ours.
fn check_directory(dir: &Path, me: u32) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(refuse(dir, "is not a directory (a link is not followed)"));
    }
    if meta.uid() != me {
        return Err(refuse(dir, "belongs to another user"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(refuse(dir, "is open to other users (it must be 0700)"));
    }
    Ok(())
}

fn refuse(dir: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} {why}, so it is not used", dir.display()),
    )
}

/// Whether the user at the other end of `stream` is the one running this, read
/// from the kernel (`SO_PEERCRED`), which the peer cannot choose.
pub fn is_me(stream: &UnixStream) -> io::Result<bool> {
    let peer = rustix::net::sockopt::socket_peercred(stream).map_err(io::Error::from)?;
    Ok(same_user(peer.uid.as_raw(), getuid().as_raw()))
}

/// Pure, so that "another user" can be tried.
pub fn same_user(peer: u32, me: u32) -> bool {
    peer == me
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("manifold-socket-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_this_user_is_this_user() {
        assert!(same_user(1000, 1000));
        assert!(!same_user(0, 1000), "not even root");
        assert!(!same_user(1001, 1000));
    }

    #[test]
    fn a_private_directory_of_ours_is_used() {
        let dir = scratch("private");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(check_directory(&dir, getuid().as_raw()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_open_to_anyone_else_is_refused() {
        let dir = scratch("open");
        for mode in [0o755, 0o750, 0o710, 0o701, 0o777] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            let error = check_directory(&dir, getuid().as_raw()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{mode:o}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_directory_that_is_another_users_is_refused() {
        let dir = scratch("other");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        // As if the uid running this were not the owner.
        assert!(check_directory(&dir, getuid().as_raw() + 1).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_in_place_of_the_directory_is_not_followed() {
        let dir = scratch("link");
        let real = dir.join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(check_directory(&link, getuid().as_raw()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_socket_is_closed_to_everyone_else_and_a_stale_one_is_replaced() {
        let dir = scratch("listen");
        let socket = dir.join("manifold/daemon.sock");
        drop(listen(&socket).unwrap());
        // The first listener is gone, but its file is left behind, as a crash would.
        assert!(socket.exists());
        let listener = listen(&socket).unwrap();
        let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // While something answers there, it is not taken over.
        let error = listen(&socket).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        drop(listener);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_makes_a_private_directory() {
        let dir = scratch("make");
        let socket = dir.join("manifold/daemon.sock");
        prepare(&socket).unwrap();
        let mode = std::fs::metadata(socket.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_connection_from_this_user_is_this_user() {
        let dir = scratch("peer");
        let path = dir.join("s");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let client = UnixStream::connect(&path).unwrap();
        let (server, _) = listener.accept().unwrap();
        assert!(is_me(&server).unwrap());
        assert!(is_me(&client).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
