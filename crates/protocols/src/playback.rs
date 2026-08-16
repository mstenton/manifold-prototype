/// Requests whether playback transport is available right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaybackAvailabilityRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaybackStateRequest {
    pub transport: PlaybackTransport,
}

/// A transport operation in playback domain terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaybackTransport {
    Play,
    Pause,
    Next,
    Previous,
}

/// Requests one playback transport operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackTransportRequest {
    pub transport: PlaybackTransport,
}
