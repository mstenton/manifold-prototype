//! A submitted web query and its result pages (§7.1).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const WEB_SEARCH: &str = "web-search";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum WebSearchMode {
    #[default]
    Web,
    Videos,
    Images,
    YouTube,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WebSearchRequest {
    pub text: String,
    #[serde(default)]
    pub mode: WebSearchMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebSearch {
    Searching,
    Found(Vec<WebResult>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub site: Option<String>,
    pub thumbnail: Option<PathBuf>,
    pub favicon: Option<PathBuf>,
    pub channel: Option<String>,
    pub duration: Option<String>,
    pub views: Option<u64>,
    pub published: Option<String>,
}
