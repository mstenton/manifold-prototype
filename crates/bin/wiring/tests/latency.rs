//! The §1.2 budget, measured on the real wiring, as one launch is: a single
//! construction, then the first frame, then keystrokes, the first of them
//! cold. Files starts a background walk when it is constructed, so building
//! many Cores in one process measures the walks competing and not a launch.
//! Run it as a fresh process per sample and take the median of the lines.
//! Prints timings only, never what was found.
//!
//! `MANIFOLD_PROVIDER=apps cargo test --release -p manifold-wiring --test latency -- --ignored --nocapture`
//! names one Provider; unset, the session is global.

use std::time::{Duration, Instant};

const WARM: usize = 15;

fn micros(duration: Duration) -> u128 {
    duration.as_micros()
}

#[test]
#[ignore = "a measurement, not a check"]
fn one_launch() {
    let started = Instant::now();
    let mut core = manifold_wiring::core();
    manifold_wiring::begin(&mut core);
    let construct = started.elapsed();

    let started = Instant::now();
    let _ = core.set_buffer("");
    let first_frame = started.elapsed();

    let mut line = format!(
        "construct={} first_frame={}",
        micros(construct),
        micros(first_frame)
    );
    // The first keystroke of a launch is the cold one: it is where a search
    // waits for the walk (§1.2).
    let started = Instant::now();
    let _ = core.set_buffer("a");
    line.push_str(&format!(" cold_a={}", micros(started.elapsed())));

    for (name, query) in [("fire", "fire"), ("running", "#running"), ("sys", "sys")] {
        let mut times = Vec::new();
        for _ in 0..WARM {
            let _ = core.set_buffer("");
            let started = Instant::now();
            let _ = core.set_buffer(query);
            times.push(started.elapsed());
        }
        times.sort();
        line.push_str(&format!(" warm_{name}={}", micros(times[WARM / 2])));
    }
    // A value over what the walk recorded, §1.2's selective case: a filter that
    // matches almost nothing has to look at every entry, so this is where a
    // stat per name would show. Counts, never what was found. The text ends in
    // a space, which closes the Modifier as a person typing it would.
    for (name, query) in [
        ("rare_size", "#size(>2gb) "),
        ("rare_age", "#modified(<1m) "),
        ("size_range", "#size(10MB..100MB) "),
        ("not_small", "#size(!<5mb) "),
        ("largest", "#file #largest "),
    ] {
        let mut times = Vec::new();
        let mut shown = 0;
        for _ in 0..WARM {
            let _ = core.set_buffer("");
            let started = Instant::now();
            shown = core.set_buffer(query).cards.len();
            times.push(started.elapsed());
        }
        times.sort();
        line.push_str(&format!(
            " warm_{name}={} n_{name}={shown}",
            micros(times[WARM / 2])
        ));
    }
    println!("SAMPLE {line}");
}
