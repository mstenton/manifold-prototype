/// Read what the secret store holds. The answer is a `SecretStore`. Listing
/// decrypts nothing.
pub struct SecretListRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretStore {
    /// Entry names, `/` separated, sorted.
    pub entries: Vec<String>,
    /// Whether there is something to manage the store with.
    pub manageable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretField {
    Password,
    Username,
    Url,
    OneTimeCode,
}

/// Put one field of an entry on the clipboard, for a short while only.
pub struct CopySecretRequest {
    pub entry: String,
    pub field: SecretField,
}

/// Open the address an entry records.
pub struct OpenSecretUrlRequest {
    pub entry: String,
}

pub struct EditSecretRequest {
    pub entry: String,
}

/// Show an entry's fields, other than the password, to the person.
pub struct ShowSecretRequest {
    pub entry: String,
}

pub struct ManageSecretsRequest;
