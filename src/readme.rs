//! The README is a link stub, and this test keeps it one. Allowed, in order:
//!
//! 1. one `#` title
//! 2. at most one image or one single-line paragraph (a licence note)
//! 3. one bullet list of exactly two items: a link to a docs.air-iq.net page,
//!    then `Contributing: https://docs.air-iq.net/contributing/`
//!
//! Anything else (more headings, paragraphs, tables, code, HTML) belongs on
//! the docs site. Run it with `make ci:readme`. Test-only: it isn't part of
//! the firmware.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

const DOCS: &str = "https://docs.air-iq.net/";
const CONTRIBUTING_URL: &str = "https://docs.air-iq.net/contributing/";

/// One top-level block of the README.
#[derive(Debug, PartialEq)]
enum Block {
    Title,
    Image,
    Line,
    List(Vec<Item>),
    /// Anything the template doesn't allow, described for the error.
    Other(String),
}

/// One bullet: its text and every link target in it.
#[derive(Debug, Default, PartialEq)]
struct Item {
    text: String,
    urls: Vec<String>,
}

/// The events inside a block, up to its matching end.
fn inner<'a>(events: &mut impl Iterator<Item = Event<'a>>) -> Vec<Event<'a>> {
    let mut depth = 1;
    let mut out = Vec::new();
    for event in events.by_ref() {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return out;
                }
            }
            _ => {}
        }
        out.push(event);
    }
    out
}

fn paragraph(events: &[Event]) -> Block {
    let only_image = matches!(events.first(), Some(Event::Start(Tag::Image { .. })))
        && matches!(events.last(), Some(Event::End(TagEnd::Image)));
    if only_image {
        return Block::Image;
    }
    match events.iter().find(|e| {
        matches!(
            e,
            Event::SoftBreak | Event::HardBreak | Event::Html(_) | Event::InlineHtml(_)
        )
    }) {
        Some(event) => Block::Other(format!("a paragraph with {event:?}")),
        None => Block::Line,
    }
}

fn list(events: &[Event]) -> Block {
    let mut items = Vec::new();
    let mut depth = 0;
    for event in events {
        match event {
            Event::Start(Tag::Item) if depth == 0 => items.push(Item::default()),
            Event::Start(Tag::Link { dest_url, .. }) => {
                if let Some(item) = items.last_mut() {
                    item.urls.push(dest_url.to_string());
                }
            }
            Event::Start(Tag::Paragraph | Tag::Emphasis | Tag::Strong) => {}
            Event::Start(tag) if depth > 0 => {
                return Block::Other(format!("{tag:?} inside a bullet"));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(item) = items.last_mut() {
                    item.text.push_str(text);
                }
            }
            Event::SoftBreak => {
                if let Some(item) = items.last_mut() {
                    item.text.push(' ');
                }
            }
            Event::Html(_) | Event::InlineHtml(_) => {
                return Block::Other("HTML inside a bullet".into());
            }
            _ => {}
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    Block::List(items)
}

fn blocks(markdown: &str) -> Vec<Block> {
    let mut events = Parser::new_ext(markdown, Options::all());
    let mut out = Vec::new();
    while let Some(event) = events.next() {
        let block = match event {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H1,
                ..
            }) => {
                inner(&mut events);
                Block::Title
            }
            Event::Start(Tag::Paragraph) => paragraph(&inner(&mut events)),
            Event::Start(Tag::List(None)) => list(&inner(&mut events)),
            Event::Start(tag) => {
                inner(&mut events);
                Block::Other(format!("{tag:?}"))
            }
            other => Block::Other(format!("{other:?}")),
        };
        out.push(block);
    }
    out
}

/// Checks the README against the template, naming the first problem.
fn check(markdown: &str) -> Result<(), String> {
    let blocks = blocks(markdown);
    let rest = match blocks.as_slice() {
        [Block::Title, rest @ ..] => rest,
        _ => return Err("start with one `#` title".into()),
    };
    let rest = match rest {
        [Block::Image | Block::Line, rest @ ..] => rest,
        rest => rest,
    };
    let items = match rest {
        [Block::List(items)] => items,
        [Block::List(_), extra, ..] => {
            return Err(format!("nothing may follow the bullets, found {extra:?}"))
        }
        [other, ..] => return Err(format!("expected the bullet list, found {other:?}")),
        [] => return Err("add the two bullets".into()),
    };
    let [docs, contributing] = items.as_slice() else {
        return Err(format!("use exactly two bullets, found {}", items.len()));
    };
    let links_docs = docs.urls.iter().any(|url| url.starts_with(DOCS))
        || docs
            .text
            .split_whitespace()
            .any(|word| word.starts_with(DOCS));
    if !links_docs {
        return Err(format!("the first bullet must link a page under {DOCS}"));
    }
    let text = contributing.text.trim();
    let plain = text == format!("Contributing: {CONTRIBUTING_URL}");
    let linked = text.starts_with("Contributing") && contributing.urls == [CONTRIBUTING_URL];
    if !(plain || linked) {
        return Err(format!(
            "the second bullet must be `Contributing: {CONTRIBUTING_URL}`"
        ));
    }
    Ok(())
}

#[test]
fn readme_matches_the_template() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/README.md");
    let markdown = std::fs::read_to_string(path).expect("README.md is readable");
    if let Err(problem) = check(&markdown) {
        panic!("README.md: {problem}. It's a link stub; details go on the docs site.");
    }
}

#[test]
fn accepts_the_template() {
    let stub = "# Open AIQ firmware\n\n\
        - Firmware: https://docs.air-iq.net/device/firmware/\n\
        - Contributing: https://docs.air-iq.net/contributing/\n";
    assert_eq!(check(stub), Ok(()));

    let with_image = "# Proto2\n\n![Proto2](renders/proto2.png)\n\n\
        - [Build it](https://docs.air-iq.net/proto2/)\n\
        - [Contributing](https://docs.air-iq.net/contributing/)\n";
    assert_eq!(check(with_image), Ok(()));

    let with_licence = "# App\n\nFlutterBluePlus needs a licence for for-profit use.\n\n\
        - App: https://docs.air-iq.net/dashboard/app/\n\
        - Contributing: https://docs.air-iq.net/contributing/\n";
    assert_eq!(check(with_licence), Ok(()));
}

#[test]
fn rejects_anything_more() {
    let bullets = "- Firmware: https://docs.air-iq.net/device/firmware/\n\
        - Contributing: https://docs.air-iq.net/contributing/\n";
    let cases = [
        bullets.to_string(),
        format!("# A\n\n## Setup\n\n{bullets}"),
        format!("# A\n\nOne.\n\nTwo.\n\n{bullets}"),
        format!("# A\n\nTwo\nlines.\n\n{bullets}"),
        format!("# A\n\n{bullets}\nMore text.\n"),
        format!("# A\n\n{bullets}- Third\n"),
        format!("# A\n\n```sh\nmake\n```\n\n{bullets}"),
        format!("# A\n\n<!-- note -->\n\n{bullets}"),
        "# A\n\n- Docs: https://example.com/\n- Contributing: https://docs.air-iq.net/contributing/\n".into(),
        "# A\n\n- Docs: https://docs.air-iq.net/x/\n- Contributing: https://example.com/\n".into(),
        "# A\n\n- Docs: https://docs.air-iq.net/x/\n  - nested\n- Contributing: https://docs.air-iq.net/contributing/\n".into(),
    ];
    for case in cases {
        assert!(check(&case).is_err(), "should fail:\n{case}");
    }
}
