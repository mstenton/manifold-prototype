/// The request kind the stdin Provider asks its Integrator, and the
/// subscription that wakes the listing when more lines arrive (§7.1).
pub const STDIN_LINES_REQUEST: &str = "stdin-lines";
pub const STDIN_LINES_SUBSCRIPTION: &str = "stdin.lines";

/// The lines that have arrived since the first `from` of them.
pub struct StdinLinesRequest {
    pub from: usize,
}

/// What arrived, in order, and whether anything more can.
pub struct StdinLines {
    pub lines: Vec<String>,
    pub ended: bool,
}
