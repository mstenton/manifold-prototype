//! Running a program the user defined (§4.2, §5.1).

use std::ffi::OsString;

/// Starts a program: `argv[0]` and then its arguments, exactly as given.
///
/// There is no shell in this and no string to parse. Each element is one
/// argument however many spaces, quotes or semicolons it holds, which is why a
/// file called `a b; rm -rf ~` is only ever a file with an odd name. `OsString`
/// and not `String` because a path is bytes, and the request must not change
/// them.
pub struct RunCommandRequest {
    pub argv: Vec<OsString>,
    pub then: AfterRun,
}

/// What becomes of what the program prints (§14). Plain, capped text in every
/// case: it is never read as a card, an action or a control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterRun {
    /// Nothing: it is started for its effect and not waited for.
    Nothing,
    /// It is waited for, and what it printed goes on the clipboard.
    Copy,
    /// It is waited for, and what it printed is shown under `title`.
    Show { title: String },
}
