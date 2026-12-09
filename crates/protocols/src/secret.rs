/// Read what the secret store holds. The answer is a `SecretStore`. Listing
/// decrypts nothing.
pub struct SecretListRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretStore {
    /// Entry names, `/` separated, sorted.
    pub entries: Vec<String>,
    /// When each entry's file was last written, in seconds since the epoch.
    /// Of the file, not of what is in it, which is never read for a listing.
    /// An entry the filesystem would not say about has none.
    pub modified: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretField {
    Password,
    Username,
    Url,
    OneTimeCode,
}

// A request that reads an entry carries `unlock`, the passphrase, once the
// store has answered that it needs one.

/// Put one field of an entry on the clipboard, for a short while only.
pub struct CopySecretRequest {
    pub entry: String,
    pub field: SecretField,
    pub unlock: Option<String>,
}

/// Open the address an entry records.
pub struct OpenSecretUrlRequest {
    pub entry: String,
    pub unlock: Option<String>,
}

pub struct EditSecretRequest {
    pub entry: String,
    pub unlock: Option<String>,
}

/// Show an entry to the person, with or without the password itself.
pub struct ShowSecretRequest {
    pub entry: String,
    pub password: bool,
    pub unlock: Option<String>,
}

/// Create an entry; the person supplies its contents. `entry` is as typed,
/// for the store to accept or refuse.
pub struct AddSecretRequest {
    pub entry: String,
}

/// Move an entry. `to` is as typed, and an existing entry is never replaced.
pub struct RenameSecretRequest {
    pub entry: String,
    pub to: String,
}

pub struct DeleteSecretRequest {
    pub entry: String,
}
