//! `manifold`: the questions asked of an installation from a terminal.
//!
//! `config check` says what is wrong with the config file, and `doctor` what is
//! there to run with. Neither opens a surface, runs a configured command or
//! prints anything a Provider holds.

use std::process::ExitCode;

const USAGE: &str = "usage: manifold config check | manifold doctor";

/// Programs an Integrator runs, and what stops working without each.
const PROGRAMS: &[(&str, &str)] = &[
    ("quickshell", "the launcher's window"),
    ("hyprctl", "windows and workspaces"),
    ("emacsclient", "the editor"),
    ("cliphist", "clipboard history"),
    ("wl-copy", "copying"),
    ("wtype", "typing text into a window"),
    ("pass", "passwords"),
    ("gpg", "passwords"),
    ("mpv", "playing streams"),
    ("qutebrowser", "the browser"),
    ("curl", "web suggestions and YouTube"),
    ("manifold-pipewire-worker", "audio outputs"),
];

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["config", "check"] => check(),
        ["doctor"] => doctor(),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn check() -> ExitCode {
    let path = manifold_config::Config::path();
    match &path {
        Some(path) if path.exists() => println!("{}", path.display()),
        Some(path) => println!("{}: not there, so the defaults", path.display()),
        None => println!("no home directory to look in, so the defaults"),
    }
    let problems = manifold_wiring::check_config();
    for problem in &problems {
        println!("  {problem}");
    }
    if problems.is_empty() {
        println!("no problems");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn doctor() -> ExitCode {
    let mut healthy = true;
    println!("manifold {}", env!("CARGO_PKG_VERSION"));
    println!("protocol version {}", manifold_session::VERSION);

    match manifold_session::socket::path()
        .and_then(|path| manifold_session::socket::reachable(&path))
    {
        Ok(()) => println!("daemon: answering"),
        Err(error) => {
            healthy = false;
            println!("daemon: not reachable ({error})");
        }
    }

    let problems = manifold_wiring::check_config().len();
    healthy &= problems == 0;
    println!("config: {problems} problems (manifold config check)");
    println!(
        "default session: {}",
        manifold_wiring::default_providers().join(", ")
    );

    for (variable, what) in [
        ("WAYLAND_DISPLAY", "a Wayland session"),
        ("HYPRLAND_INSTANCE_SIGNATURE", "Hyprland"),
    ] {
        let there = std::env::var_os(variable).is_some();
        println!("{what}: {}", if there { "yes" } else { "not from here" });
    }

    // A missing program costs its own feature and nothing else, so it does not
    // make the installation unhealthy.
    let path = std::env::var_os("PATH").unwrap_or_default();
    let missing: Vec<_> = PROGRAMS
        .iter()
        .filter(|(program, _)| !std::env::split_paths(&path).any(|d| d.join(program).is_file()))
        .collect();
    for (program, what) in &missing {
        println!("not installed: {program} ({what})");
    }
    if missing.is_empty() {
        println!("programs: all found");
    }

    if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
