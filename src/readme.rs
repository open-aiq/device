//! The README is a link stub, and these tests keep it one. The rule is the
//! same in every Open AIQ repository (README-SPEC.md): LF line endings, one
//! trailing newline, and exactly these lines:
//!
//! ```text
//! # <Title>
//!
//! [optional: ![alt](path)  or  License: <text>]
//! [blank line, only after the optional line]
//! - <Label>: https://docs.air-iq.net/<path>
//! - Contributing: https://docs.air-iq.net/contributing/
//! ```
//!
//! The docs bullet may wrap once: `- <Label>:` then the URL alone on the next
//! line, indented two spaces. Everything else (more headings, prose, tables,
//! code, HTML) belongs on the docs site. The check is two passes: the raw
//! lines must match the shape above, and pulldown-cmark must find no HTML
//! anywhere. Run it with `make ci:readme`. Test-only: not part of the firmware.

use pulldown_cmark::{Event, Options, Parser};

const DOCS: &str = "https://docs.air-iq.net/";
const CONTRIBUTING: &str = "- Contributing: https://docs.air-iq.net/contributing/";
const LICENCE: &str = "License: ";
/// Longest optional licence line, so it can't turn into a paragraph.
const LICENCE_MAX_CHARS: usize = 120;

/// Reads the README at `path` and checks it.
fn check_file(path: &str) -> Result<(), String> {
    let markdown = std::fs::read_to_string(path).map_err(|e| format!("can't read it ({e})"))?;
    check(&markdown)
}

/// Checks a README, naming the first problem.
fn check(markdown: &str) -> Result<(), String> {
    check_lines(markdown)?;
    check_html(markdown)
}

/// Pass 1: the raw lines must be exactly the template.
fn check_lines(markdown: &str) -> Result<(), String> {
    if markdown.is_empty() {
        return Err("it's empty".into());
    }
    if markdown.starts_with('\u{feff}') {
        return Err("remove the byte-order mark".into());
    }
    if markdown.contains('\r') {
        return Err("use LF line endings, not CRLF".into());
    }
    let Some(body) = markdown.strip_suffix('\n') else {
        return Err("end with one newline".into());
    };
    if body.ends_with('\n') {
        return Err("end with exactly one newline, not blank lines".into());
    }
    let lines: Vec<&str> = body.split('\n').collect();
    let mut at = 0;
    let mut next = |want: &str| -> Result<&str, String> {
        let line = lines.get(at).copied().ok_or(format!("add {want}"))?;
        at += 1;
        Ok(line)
    };

    let title = next("the `# <Title>` line")?;
    if !is_title(title) {
        return Err(format!("line 1 must be one `# <Title>`, found {title:?}"));
    }
    if !next("a blank line after the title")?.is_empty() {
        return Err("leave one blank line after the title".into());
    }

    let mut line = next("the docs bullet")?;
    if is_image(line) || is_licence(line) {
        if !next("a blank line after the optional line")?.is_empty() {
            return Err("leave one blank line after the image or licence line".into());
        }
        line = next("the docs bullet")?;
    }

    if is_label_only(line) {
        let url = next("the docs URL under the wrapped bullet")?;
        let ok = url.strip_prefix("  ").is_some_and(is_docs_url);
        if !ok {
            return Err(format!(
                "a wrapped docs bullet continues with only `  {DOCS}<path>`, found {url:?}"
            ));
        }
    } else if !is_docs_bullet(line) {
        return Err(format!(
            "the first bullet must be `- <Label>: {DOCS}<path>`, found {line:?}"
        ));
    }

    let contributing = next("the Contributing bullet")?;
    if contributing != CONTRIBUTING {
        return Err(format!(
            "the second bullet must be exactly `{CONTRIBUTING}`, found {contributing:?}"
        ));
    }
    if let Some(extra) = lines.get(at) {
        return Err(format!("nothing may follow the bullets, found {extra:?}"));
    }
    Ok(())
}

/// Pass 2: no HTML anywhere, including inside the title or a label.
fn check_html(markdown: &str) -> Result<(), String> {
    for event in Parser::new_ext(markdown, Options::all()) {
        if let Event::Html(html) | Event::InlineHtml(html) = event {
            return Err(format!("remove the HTML {:?}", html.as_ref()));
        }
    }
    Ok(())
}

/// `# <Title>`: one ATX H1 with some text.
fn is_title(line: &str) -> bool {
    line.strip_prefix("# ")
        .is_some_and(|text| !text.trim().is_empty() && !text.starts_with('#'))
}

/// `![alt](path)`: a single image and nothing else.
fn is_image(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("![") else {
        return false;
    };
    let Some((alt, rest)) = rest.split_once("](") else {
        return false;
    };
    let Some(path) = rest.strip_suffix(')') else {
        return false;
    };
    !alt.contains(['[', ']'])
        && !path.is_empty()
        && !path.contains(|c: char| c.is_whitespace() || "()<>".contains(c))
}

/// `License: <text>`: one short line.
fn is_licence(line: &str) -> bool {
    line.strip_prefix(LICENCE).is_some_and(|text| {
        !text.trim().is_empty()
            && line.chars().count() <= LICENCE_MAX_CHARS
            && !text.contains(['<', '>'])
    })
}

/// A bullet label: plain words, no link, image, code or emphasis syntax.
fn is_label(label: &str) -> bool {
    !label.trim().is_empty()
        && label.trim() == label
        && !label.contains(|c: char| ":[]()<>*_`!#\\".contains(c))
}

/// `https://docs.air-iq.net/<path>`, the whole string, no spaces.
fn is_docs_url(url: &str) -> bool {
    url.strip_prefix(DOCS)
        .is_some_and(|path| !path.contains(|c: char| c.is_whitespace() || "<>".contains(c)))
}

/// `- <Label>: https://docs.air-iq.net/<path>` on one line.
fn is_docs_bullet(line: &str) -> bool {
    line.strip_prefix("- ")
        .and_then(|rest| rest.split_once(": "))
        .is_some_and(|(label, url)| is_label(label) && is_docs_url(url))
}

/// `- <Label>:`, the first line of a wrapped docs bullet.
fn is_label_only(line: &str) -> bool {
    line.strip_prefix("- ")
        .and_then(|rest| rest.strip_suffix(':'))
        .is_some_and(is_label)
}

#[test]
fn readme_matches_the_template() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/README.md");
    if let Err(problem) = check_file(path) {
        panic!("README.md: {problem}. It's a link stub; details go on the docs site.");
    }
}

#[cfg(test)]
mod rules {
    use super::*;

    const DOCS_BULLET: &str = "- Firmware: https://docs.air-iq.net/device/firmware/\n";
    const BULLETS: &str = "- Firmware: https://docs.air-iq.net/device/firmware/\n\
        - Contributing: https://docs.air-iq.net/contributing/\n";

    fn stub(before_bullets: &str) -> String {
        format!("# A\n\n{before_bullets}{BULLETS}")
    }

    fn rejects(cases: &[&str]) {
        for case in cases {
            assert!(check(case).is_err(), "should fail:\n{case}");
        }
    }

    #[test]
    fn accepts_the_template() {
        let accepted = [
            stub(""),
            stub("![Proto2](renders/proto2-iso.png)\n\n"),
            stub("License: FlutterBluePlus needs a paid licence for for-profit use.\n\n"),
            "# Proto2: devkit carrier\n\n\
             - Build, wiring, ordering:\n  https://docs.air-iq.net/proto2/\n\
             - Contributing: https://docs.air-iq.net/contributing/\n"
                .to_string(),
        ];
        for case in accepted {
            assert_eq!(check(&case), Ok(()), "should pass:\n{case}");
        }
    }

    #[test]
    fn rule_1_missing_or_empty() {
        assert!(check_file("/nonexistent/README.md").is_err());
        rejects(&["", "\n"]);
    }

    #[test]
    fn rule_2_front_matter() {
        rejects(&[
            &format!("---\ntitle: A\n---\n{}", stub("")),
            &format!("+++\ntitle = \"A\"\n+++\n{}", stub("")),
        ]);
    }

    #[test]
    fn rule_3_html() {
        rejects(&[
            &stub("<!-- markdownlint-disable -->\n\n"),
            &format!("# A <!-- off -->\n\n{BULLETS}"),
            &format!("# A <img src=x>\n\n{BULLETS}"),
            &format!("{}<details>old</details>\n", stub("")),
            "# A\n\n- Fw <b>x</b>: https://docs.air-iq.net/x/\n\
             - Contributing: https://docs.air-iq.net/contributing/\n",
        ]);
        // The line pass alone lets an HTML title through; the parser pass
        // must catch it.
        assert!(check_lines(&format!("# A <img src=x>\n\n{BULLETS}")).is_ok());
        assert!(check_html(&format!("# A <img src=x>\n\n{BULLETS}")).is_err());
    }

    #[test]
    fn rule_4_headings() {
        rejects(&[
            &format!("A\n=\n\n{BULLETS}"),
            &format!("\n# A\n\n{BULLETS}"),
            &format!("   # A\n\n{BULLETS}"),
            &format!("## A\n\n{BULLETS}"),
            &format!("# A\n\n## Setup\n\n{BULLETS}"),
            &format!("#A\n\n{BULLETS}"),
            &format!("# A\n{BULLETS}"),
        ]);
    }

    #[test]
    fn rule_5_optional_line() {
        rejects(&[
            &stub("FlutterBluePlus needs a licence.\n\n"),
            &stub("License: two\nlines.\n\n"),
            &stub("![a](a.png) ![b](b.png)\n\n"),
            &stub("![a](a.png)\n![b](b.png)\n\n"),
            &stub("![a](a.png)\n\nLicense: MIT\n\n"),
            &stub(&format!("License: {}\n\n", "x".repeat(LICENCE_MAX_CHARS))),
            &stub("![a](a.png)\n"),
        ]);
    }

    #[test]
    fn rule_6_two_bullets() {
        rejects(&[
            "# A\n\n- Contributing: https://docs.air-iq.net/contributing/\n",
            &format!("{}- Third\n", stub("")),
            "# A\n\n* Firmware: https://docs.air-iq.net/x/\n\
             * Contributing: https://docs.air-iq.net/contributing/\n",
            "# A\n\n+ Firmware: https://docs.air-iq.net/x/\n\
             - Contributing: https://docs.air-iq.net/contributing/\n",
        ]);
    }

    #[test]
    fn rule_7_docs_bullet() {
        let contributing = "- Contributing: https://docs.air-iq.net/contributing/\n";
        let bullet = |first: &str| format!("# A\n\n{first}{contributing}");
        rejects(&[
            &bullet("- https://docs.air-iq.net/x/\n"),
            &bullet("- [Docs](https://docs.air-iq.net/x/)\n"),
            &bullet("- **Docs**: https://docs.air-iq.net/x/\n"),
            &bullet("- `Docs`: https://docs.air-iq.net/x/\n"),
            &bullet("- Docs: https://evil.example/?u=https://docs.air-iq.net/\n"),
            &bullet("- Docs: not https://docs.air-iq.net/ at all\n"),
            &bullet("- Docs: https://docs.air-iq.net/x/ and https://example.com/\n"),
            &bullet("- Docs: <https://docs.air-iq.net/x/>\n"),
            &bullet("- Docs: https://example.com/\n"),
            &bullet("- Docs:\n  run make init first\n"),
            &bullet("- Docs:\n  https://docs.air-iq.net/x/\n  more prose\n"),
            &bullet("- Docs: https://docs.air-iq.net/x/\n  more prose\n"),
            &bullet("- Docs: https://docs.air-iq.net/x/\n\n  Second paragraph.\n"),
            &bullet("- Docs: https://docs.air-iq.net/x/\nlazy continuation\n"),
            &bullet("- Docs: https://docs.air-iq.net/x/\n  - nested\n"),
            &bullet("- ![x](y.png) Docs: https://docs.air-iq.net/x/\n"),
        ]);
    }

    #[test]
    fn rule_8_contributing_bullet() {
        let with = |second: &str| format!("# A\n\n{DOCS_BULLET}{second}");
        rejects(&[
            &with("- [Contributing](https://docs.air-iq.net/contributing/)\n"),
            &with("- [Contributing](https://evil.example/)\n"),
            &with("- **Contributing**: https://docs.air-iq.net/contributing/\n"),
            &with("- Contributing: https://docs.air-iq.net/contributing/ \n"),
            &with("- Contributing: https://docs.air-iq.net/contributing\n"),
            &with("- Contributing: https://example.com/\n"),
            &with("- Contributing and more: https://docs.air-iq.net/contributing/\n"),
        ]);
    }

    #[test]
    fn rule_9_line_endings_and_other_blocks() {
        rejects(&[
            &stub("").replace('\n', "\r\n"),
            &format!("{}\nMore text.\n", stub("")),
            &format!("{}\n[a]: https://example.com/\n", stub("")),
            &stub("[a]: https://example.com/\n\n"),
            &stub("```sh\nmake\n```\n\n"),
            &stub("| a | b |\n| - | - |\n\n"),
            &stub("> quote\n\n"),
            &format!("\u{feff}{}", stub("")),
        ]);
    }

    #[test]
    fn rule_10_nothing_after() {
        rejects(&[
            &format!("{}\n", stub("")),
            stub("").trim_end(),
            &format!("{}more\n", stub("")),
            &format!("{}  \n", stub("")),
        ]);
    }
}
