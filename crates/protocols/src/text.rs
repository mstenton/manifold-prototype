use std::path::PathBuf;

/// Put text on the clipboard.
pub struct CopyTextRequest {
    pub text: String,
}

/// Type text into whatever has the keyboard once this session has closed.
pub struct InsertTextRequest {
    pub text: String,
}

/// Move `value` to the front of the most-recently-used list kept at `list`,
/// one value per line.
pub struct RecordUseRequest {
    pub list: PathBuf,
    pub value: String,
}
