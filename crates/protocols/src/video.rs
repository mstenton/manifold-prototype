//! Searching a video site (§4.2, §6.1): the text, and what has come back.
//!
//! A search takes seconds and is never waited for on the keystroke path, so the
//! answer is in two states and a Provider asks for the one that exists now.

use std::path::PathBuf;

/// Asks what a video search for `text` has found so far.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VideoSearchRequest {
    pub text: String,
}

/// What is known of a search now. `Searching` is not `Found` of nothing: the
/// answer has not arrived, and a list that is still filling must not be taken
/// for one that is empty (§5.10).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VideoSearch {
    Searching,
    Found(Vec<Video>),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
    pub seconds: Option<u64>,
    pub views: Option<u64>,
    /// When it was published, as the site words it ("2y ago"). It is the
    /// site's text and not a date: the search listing carries only that.
    pub published: Option<String>,
    /// Where the video is, as an address to open.
    pub url: String,
    /// Where its picture is, which only the Integrator that serves it goes to.
    pub thumbnail: Option<String>,
    /// Where its picture is, or will be: the path is given with the answer,
    /// before the file is there, so a card is its final shape when it is
    /// first shown and the picture fills a space already kept (§10.5). The
    /// Integrator says when it has landed (§6.2). None if there is none to be.
    pub picture: Option<PathBuf>,
}

/// Asks for a video's picture as a file. Answered at once from what is on
/// disk; if it is not, the Integrator starts fetching it and says it timed out,
/// and tells the open panel when it lands (§6.2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VideoThumbnailRequest {
    pub id: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VideoThumbnail {
    pub path: PathBuf,
}
