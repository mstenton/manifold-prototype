//! The key the history is sealed with, and where it lives.
//!
//! The history is notification text: messages, one-time codes. It is written to
//! disk only sealed, and the key is never on disk. It is held in the kernel's
//! per-user keyring, which lives while the user has a login and is gone when the
//! last one ends. So a copy of the disk, or of the state directory in a backup,
//! is unreadable, and after logging out and in the old history is unreadable
//! even to this user: it is dropped and a new one begins. That is the retention
//! the design fixes, not a setting.

use std::io;

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
/// Binds a sealed file to what it is, so that one sealed for another purpose
/// with the same key does not open as this.
const CONTEXT: &[u8] = b"manifold notifications v1";

pub trait Vault: Send + Sync {
    /// The key, made the first time it is asked for.
    fn key(&self) -> io::Result<[u8; KEY_LEN]>;
}

/// The user keyring of the kernel (`keyctl`), under a name.
pub struct KernelKeyring(pub &'static str);

/// What the daemon uses.
pub const KEY_NAME: &str = "manifold:notifications";

impl Vault for KernelKeyring {
    fn key(&self) -> io::Result<[u8; KEY_LEN]> {
        use linux_keyutils::{KeyRing, KeyRingIdentifier};
        let other = |error: linux_keyutils::KeyError| io::Error::other(error.to_string());
        let ring = KeyRing::from_special_id(KeyRingIdentifier::User, true).map_err(other)?;
        if let Ok(found) = ring.search(self.0) {
            let held = found.read_to_vec().map_err(other)?;
            if let Ok(key) = <[u8; KEY_LEN]>::try_from(held.as_slice()) {
                return Ok(key);
            }
        }
        let mut key = [0u8; KEY_LEN];
        rustix::rand::getrandom(&mut key, rustix::rand::GetRandomFlags::empty())
            .map_err(io::Error::from)?;
        ring.add_key(self.0, &key).map_err(other)?;
        Ok(key)
    }
}

/// `nonce || ciphertext`, with a nonce that is new every time.
pub fn seal(key: &[u8; KEY_LEN], plaintext: &[u8]) -> io::Result<Vec<u8>> {
    let mut nonce = [0u8; NONCE_LEN];
    rustix::rand::getrandom(&mut nonce, rustix::rand::GetRandomFlags::empty())
        .map_err(io::Error::from)?;
    let sealed = XChaCha20Poly1305::new(key.into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad: CONTEXT,
            },
        )
        .map_err(|_| io::Error::other("could not seal"))?;
    let mut out = nonce.to_vec();
    out.extend(sealed);
    Ok(out)
}

/// The plaintext, or `None` for anything that is not exactly what `seal` made
/// with this key: another key, a changed byte, a short file.
pub fn open(key: &[u8; KEY_LEN], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < NONCE_LEN {
        return None;
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad: CONTEXT,
            },
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; KEY_LEN] = [7; KEY_LEN];

    #[test]
    fn what_is_sealed_opens_with_the_same_key() {
        let sealed = seal(&KEY, b"one-time code 481516").unwrap();
        assert_eq!(open(&KEY, &sealed).unwrap(), b"one-time code 481516");
    }

    #[test]
    fn the_sealed_bytes_do_not_contain_the_text() {
        let sealed = seal(&KEY, b"one-time code 481516").unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"481516"));
    }

    #[test]
    fn another_key_a_changed_byte_or_a_short_file_does_not_open() {
        let sealed = seal(&KEY, b"text").unwrap();
        assert_eq!(open(&[8; KEY_LEN], &sealed), None);
        for at in [0, NONCE_LEN, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert_eq!(open(&KEY, &changed), None, "byte {at}");
        }
        assert_eq!(open(&KEY, &sealed[..10]), None);
        assert_eq!(open(&KEY, &[]), None);
    }

    #[test]
    fn the_same_text_is_sealed_differently_each_time() {
        assert_ne!(seal(&KEY, b"text").unwrap(), seal(&KEY, b"text").unwrap());
    }

    #[test]
    fn the_kernel_keyring_gives_the_same_key_twice() {
        // Not the daemon's own name: a test must not decide the real key.
        let vault = KernelKeyring("manifold:test-vault");
        let first = vault.key().unwrap();
        assert_eq!(vault.key().unwrap(), first);
        assert_ne!(first, [0; KEY_LEN]);
    }
}
