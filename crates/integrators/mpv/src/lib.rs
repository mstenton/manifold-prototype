//! Playing an address in mpv (§4, §5.1). Which addresses it can play is
//! knowledge about this program and what it hands off to, so it lives here and
//! is asked as a premise (§6.1) rather than guessed by whoever lists the item.

use std::{io::ErrorKind, os::unix::process::CommandExt, process::Stdio};

use manifold_integrator::Integrator;
use manifold_protocols::{PlayUrlRequest, PlayableUrlRequest};
use manifold_vocab::{InvocationRequest, Outcome, PremiseRequest, RequestKind, Unavailable};

/// Answered from the address alone: no process and no network, because it is
/// asked while an action menu is being built (§1.2).
fn playable(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = path.split('#').next().unwrap_or_default();
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let has = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .any(|(key, value)| key == name && !value.is_empty())
    };
    match host.to_ascii_lowercase().as_str() {
        "youtu.be" => !path.is_empty(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => match path {
            "watch" => has("v"),
            "playlist" => has("list"),
            _ => ["shorts/", "live/", "embed/"]
                .iter()
                .any(|prefix| path.strip_prefix(prefix).is_some_and(|id| !id.is_empty())),
        },
        _ => false,
    }
}

pub struct MpvIntegrator {
    program: String,
}

impl Default for MpvIntegrator {
    fn default() -> Self {
        Self {
            program: "mpv".to_string(),
        }
    }
}

impl Integrator for MpvIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("url-play".into())]
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("url-playable".into())]
    }

    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        let request = request
            .payload
            .downcast_ref::<PlayableUrlRequest>()
            .ok_or(Unavailable::Failed)?;
        Ok(playable(&request.url))
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let request = request
            .payload
            .downcast_ref::<PlayUrlRequest>()
            .ok_or(Unavailable::Failed)?;
        // Resolving a stream takes seconds; the window says it is coming.
        // Its own process group, so it outlives the launcher. `--` keeps an
        // address from ever being read as an option.
        manifold_integrator::environment::command(&self.program)
            .args(["--force-window=immediate", "--", &request.url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|child| {
                manifold_integrator::environment::detached(child);
                Outcome::Succeeded
            })
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_are_playable_and_other_pages_are_not() {
        for url in [
            "https://www.youtube.com/watch?v=abc",
            "https://youtube.com/watch?list=x&v=abc#t=3",
            "https://m.youtube.com/shorts/abc",
            "https://music.youtube.com/playlist?list=x",
            "https://www.youtube.com/live/abc?si=1",
            "https://youtu.be/abc",
        ] {
            assert!(playable(url), "{url}");
        }
        for url in [
            "https://www.youtube.com/",
            "https://www.youtube.com/@channel",
            "https://www.youtube.com/results?search_query=watch",
            "https://www.youtube.com/watch?v=",
            "https://youtu.be/",
            "https://youtube.com.example/watch?v=abc",
            "https://example.com/watch?v=abc",
            "youtube.com/watch?v=abc",
        ] {
            assert!(!playable(url), "{url}");
        }
    }

    #[test]
    fn a_missing_player_is_reported_not_installed() {
        let integrator = MpvIntegrator {
            program: "/no/such/player".to_string(),
        };
        let outcome = integrator.invoke(&InvocationRequest {
            kind: RequestKind("url-play".into()),
            payload: Box::new(PlayUrlRequest {
                url: "https://youtu.be/abc".to_string(),
            }),
        });
        assert_eq!(outcome, Err(Unavailable::NotInstalled));
    }
}
