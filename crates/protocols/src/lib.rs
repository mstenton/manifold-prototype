//! Shared request payloads for capabilities implemented by separate roles.

mod application;
mod audio;
pub use audio::{AudioOutput, AudioOutputCommand, AudioOutputListRequest, AudioOutputRequest};
mod browser;
mod choose;
mod clipboard;
mod command;
mod content_search;
mod copy_file;
mod delete_file;
mod editor;
pub use editor::{
    AgendaEntry, AgendaRequest, BufferOperation, BufferRequest, CaptureRequest, CaptureTarget,
    CaptureTargetsRequest, CompleteEntryRequest, EditorBuffer, EditorPlace, EditorState,
    EditorStateRequest, ForgetRecentRequest, OpenEditorPlaceRequest,
};
mod filesystem_enumeration;
mod game;
mod music;
mod notification;
mod paths_exist;
mod player;
pub use player::{Player, PlayerCommand, PlayerCommandRequest, PlayerListRequest};
mod playback;
mod repository_description;
mod repository_description_request;
mod repository_state;
mod secret;
mod stdin;
mod suggest;
mod system;
mod text;
mod video;
mod web_search;
mod worktree;

pub use application::{
    CloseWindowRequest, FocusWindowRequest, FocusWorkspaceRequest, LaunchApplicationRequest,
    OpenTerminalRequest, PlacedWindow, Window, WindowListRequest, Workspace, WorkspaceListRequest,
};
pub use browser::{
    BrowserHistoryRequest, BrowserPages, BrowserPagesRequest, BrowserPrepareRequest,
    LaunchBrowserRequest, OpenPathRequest, OpenTarget, OpenUrlRequest, Page, PlaceUrlRequest,
    PlaceableUrlRequest, PlayUrlRequest, PlayableUrlRequest, Tab, TabOperation, TabRequest,
    search_url, youtube_media,
};
pub use choose::{CHOOSE_REQUEST, ChooseRequest};
pub use clipboard::{
    Clipping, ClippingContent, ClippingListRequest, DeleteClippingRequest, InsertClippingRequest,
    RestoreClippingRequest, SearchClippingRequest,
};
pub use command::{AfterRun, RunCommandRequest};
pub use content_search::{
    ContentMatch, ContentMatches, ContentSearchRequest, EditPathRequest, ReadsAsText,
};
pub use copy_file::CopyFileRequest;
pub use delete_file::DeleteFileRequest;
pub use filesystem_enumeration::{
    FilesystemBatch, FilesystemEntry, FilesystemExclusion, FilesystemSnapshot,
    FilesystemSnapshotReadRequest, Measure,
};
pub use game::{
    Contact, ContactListRequest, ContactOperation, ContactRequest, Game, GameCatalog,
    GameCatalogRequest, GameClient, GameClientRequest, GameCollection, GameCollectionsRequest,
    GameListRequest, GamePage, GamePlace, InstallGameRequest, LaunchGameRequest,
    OpenGamePlaceRequest, ShowGameRequest, UninstallGameRequest,
};
pub use music::{
    MUSIC_LIBRARY_TARGET_ATTRIBUTE, MusicArtwork, MusicArtworkRequest, MusicLibraryRequest,
    MusicLibraryResult, MusicNowPlaying, MusicNowPlayingRequest, MusicPlaybackOperation,
    MusicPlaybackRequest, MusicPlaybackTarget, MusicQueue, MusicQueueRequest, MusicTrack,
};
pub use notification::{
    ClearNotificationsRequest, DismissNotificationRequest, InvokeNotificationActionRequest,
    NOTIFICATIONS_CHANGED, Notification, NotificationListRequest, Urgency,
};
pub use paths_exist::PathsExistRequest;
pub use playback::{
    PlaybackAvailabilityRequest, PlaybackStateRequest, PlaybackTransport, PlaybackTransportRequest,
};
pub use repository_description::RepositoryDescription;
pub use repository_description_request::RepositoryDescriptionRequest;
pub use repository_state::RepositoryStateRequest;
pub use secret::{
    AddSecretRequest, CopySecretRequest, DeleteSecretRequest, EditSecretRequest,
    OpenSecretUrlRequest, RenameSecretRequest, SecretField, SecretListRequest, SecretStore,
    ShowSecretRequest,
};
pub use stdin::{STDIN_LINES_REQUEST, STDIN_LINES_SUBSCRIPTION, StdinLines, StdinLinesRequest};
pub use suggest::SuggestRequest;
pub use system::SystemFamily;
pub use text::{InsertTextRequest, RecordUseRequest};
pub use video::{Video, VideoSearch, VideoSearchRequest, VideoThumbnail, VideoThumbnailRequest};
pub use web_search::{WEB_SEARCH, WebResult, WebSearch, WebSearchMode, WebSearchRequest};
pub use worktree::WorktreeRequest;
