//! Shared request payloads for capabilities implemented by separate roles.

mod copy_file;
mod delete_file;
mod repository_state;

pub use copy_file::CopyFileRequest;
pub use delete_file::DeleteFileRequest;
pub use repository_state::RepositoryStateRequest;
