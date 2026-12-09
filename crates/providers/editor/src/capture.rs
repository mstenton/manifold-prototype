//! Reading what is typed as an entry. Each keystroke re-reads the line, so the
//! cards show what would be written before it is.
//!
//! `Call the vet !fri :home: // ask about the cat` is a title, a day, a tag
//! and a body.

use manifold_protocols::CaptureTarget;
use manifold_vocab::Item;

use crate::{item, text};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Draft {
    title: String,
    body: String,
    when: Option<String>,
    tags: Vec<String>,
}

pub(crate) fn read(line: &str) -> Draft {
    let (head, body) = line.split_once("//").unwrap_or((line, ""));
    let mut draft = Draft {
        body: body.trim().to_string(),
        ..Draft::default()
    };
    let mut title = Vec::new();
    for word in head.split_whitespace() {
        if let Some(when) = word.strip_prefix('!').filter(|when| !when.is_empty()) {
            draft.when = Some(when.to_string());
        } else if word.len() > 2 && word.starts_with(':') && word.ends_with(':') {
            let tags = word.split(':').filter(|tag| !tag.is_empty());
            draft.tags.extend(tags.map(str::to_string));
        } else {
            title.push(word);
        }
    }
    draft.title = title.join(" ");
    draft
}

/// One card for each place the entry could go. Nothing can be captured until
/// there is a title.
pub(crate) fn cards(line: &str, targets: &[CaptureTarget]) -> Vec<Item> {
    let draft = read(line);
    targets.iter().map(|target| card(&draft, target)).collect()
}

fn card(draft: &Draft, target: &CaptureTarget) -> Item {
    let file = target
        .file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tags = (!draft.tags.is_empty()).then(|| format!(":{}:", draft.tags.join(":")));
    let details: Vec<String> = [
        Some(format!("{} in {file}", target.label)),
        draft.when.as_ref().map(|when| format!("scheduled {when}")),
        tags,
        (!draft.body.is_empty()).then(|| draft.body.clone()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let ready = !draft.title.is_empty();
    let primary = if ready {
        draft.title.clone()
    } else {
        format!("{}: type a title  !day  :tag:  // body", target.label)
    };
    let mut attributes = vec![
        text("capture-target", &target.id),
        text("capture-title", &draft.title),
        text("capture-body", &draft.body),
        text("capture-tags", draft.tags.join(":")),
    ];
    if let Some(when) = &draft.when {
        attributes.push(text("capture-when", when));
    }
    let glyph = match target.id.as_str() {
        "task" => "\u{f058}",
        "journal" => "\u{f02d}",
        _ => "\u{f249}",
    };
    item(
        format!("capture:{}", target.id),
        // Without a title there is nothing to do with it.
        if ready { "Capture" } else { "Draft" },
        if ready {
            &["capture"]
        } else {
            &["editor-child"]
        },
        attributes,
        (glyph, primary, Some(details.join(" · "))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_title_a_day_tags_and_a_body() {
        assert_eq!(
            read("Call the vet !fri :home:pets: // about the cat"),
            Draft {
                title: "Call the vet".to_string(),
                body: "about the cat".to_string(),
                when: Some("fri".to_string()),
                tags: vec!["home".to_string(), "pets".to_string()],
            }
        );
        assert_eq!(read("wow! it works").title, "wow! it works");
    }
}
