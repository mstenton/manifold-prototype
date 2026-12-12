//! The startup timeline (§1.2). With `MANIFOLD_TRACE` set, each mark prints the
//! milliseconds since the first one, so the cost of a launch can be read as
//! phases and not guessed from a total. Without it a mark is one atomic load.
//!
//! The first line carries the wall clock in microseconds, so a harness that
//! noted the time before it spawned the process can work out how long exec and
//! dynamic linking took, which no mark inside the process can see.

use std::{sync::OnceLock, time::Instant};

/// When the first mark was made; none if tracing is off.
static START: OnceLock<Option<Instant>> = OnceLock::new();

/// One line of the timeline, as the harness reads it.
fn line(elapsed_ms: f64, label: &str) -> String {
    format!("TRACE {elapsed_ms:9.3} {label}")
}

/// Notes that `label` has been reached. Nothing is printed unless tracing is on.
pub fn mark(label: &str) {
    let start = START.get_or_init(|| {
        std::env::var_os("MANIFOLD_TRACE")?;
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_micros());
        eprintln!("TRACE epoch_us {epoch}");
        Some(Instant::now())
    });
    if let Some(start) = start {
        eprintln!("{}", line(start.elapsed().as_secs_f64() * 1000.0, label));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_the_elapsed_time_then_the_label() {
        assert_eq!(line(12.3456, "painted"), "TRACE    12.346 painted");
        assert_eq!(line(0.0, "main"), "TRACE     0.000 main");
        // What the harness reads: the word, the number, then the label.
        let said = line(7.0, "frame callback");
        let parts: Vec<_> = said.split_whitespace().collect();
        assert_eq!(parts, ["TRACE", "7.000", "frame", "callback"]);
    }
}
