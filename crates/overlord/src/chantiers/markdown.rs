//! The chantiers file's markdown: a `## Title` per chantier, one step per `- [ ]` (to do), `- [~]` (doing, optionally
//! ending ` · 40%`) or `- [x]` (done) line, anything else left alone. Every edit here returns the whole new text with
//! the lines it did not touch byte for byte as they were.

use serde::Serialize;
use utoipa::ToSchema;

/// Where an open step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChantierStepState {
    Todo,
    Doing,
}

/// A step that is not done: its text without the trailing ` · 40%`, and that percentage for a step being done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChantierStep {
    pub text: String,
    /// The ticket this step follows (`[ticket:<slug>]` in its text): the daemon ticks the step once that ticket is closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub ticket: Option<String>,
    /// The line as the file holds it (marker and percent included), which an Undo writes back.
    pub line: String,
    /// How many open steps of the chantier come before it.
    pub position: usize,
    pub state: ChantierStepState,
    /// 0 to 100; null for a step to do, or doing with no percentage.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub percent: Option<u8>,
}

/// A `## Title` section and its open steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Chantier {
    pub title: String,
    pub steps: Vec<ChantierStep>,
}

/// The slug of the first `[ticket:<slug>]` in `text`: a slug as tickets name them (`a-z`, `0-9`, `.`, `_`, `-`).
pub fn ticket_ref(text: &str) -> Option<&str> {
    let start = text.find("[ticket:")? + "[ticket:".len();
    let slug = &text[start..start + text[start..].find(']')?];
    let valid = slug.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    valid.then_some(slug)
}

/// Every `## Title` of the file, in order, steps or not.
pub fn titles(markdown: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for title in markdown.lines().filter_map(heading) {
        if !seen.iter().any(|t| t == title) {
            seen.push(title.to_owned());
        }
    }
    seen
}

/// `markdown` with `- [ ] text` added to the chantier titled `title`: after its last step line, else right after its
/// heading, else under a new heading at the end of the file.
pub fn with_added_step(markdown: &str, title: &str, text: &str) -> String {
    let eol = if markdown.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = markdown.split_inclusive('\n').map(str::to_owned).collect();
    if let Some(last) = lines.last_mut()
        && !last.ends_with('\n')
    {
        last.push_str(eol);
    }
    let mut in_section = false;
    let mut after_heading = None;
    let mut after_last_step = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some(section) = heading(line) {
            if in_section {
                break;
            }
            in_section = section == title;
            if in_section {
                after_heading = Some(i + 1);
            }
        } else if in_section && step_line(line).is_some() {
            after_last_step = Some(i + 1);
        }
    }
    let new_line = format!("- [ ] {text}{eol}");
    if let Some(at) = after_last_step.or(after_heading) {
        lines.insert(at, new_line);
    } else {
        if !lines.is_empty() {
            lines.push(eol.to_owned());
        }
        lines.push(format!("## {title}{eol}"));
        lines.push(new_line);
    }
    lines.concat()
}

/// The title of a `## Title` line.
fn heading(line: &str) -> Option<&str> {
    line.trim_end().strip_prefix("## ").map(str::trim)
}

/// A step line's marker and text (percentage included): `- [ ] text`, `- [~] text`, `- [x] text`, indented or not.
fn step_line(line: &str) -> Option<(char, &str)> {
    let rest = line.trim().strip_prefix("- [")?;
    let mut chars = rest.chars();
    let marker = chars.next()?;
    let text = chars.as_str().strip_prefix(']')?.trim();
    (matches!(marker, ' ' | '~' | 'x' | 'X') && !text.is_empty()).then_some((marker, text))
}

/// `text` without its trailing ` · 40%`, and that percentage (capped at 100).
fn split_percent(text: &str) -> (&str, Option<u8>) {
    let parsed = text.rsplit_once('·').and_then(|(head, tail)| {
        let digits = tail.trim().strip_suffix('%')?.trim();
        let valid = (1..=3).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
        let percent = valid.then(|| digits.parse::<u16>().ok()).flatten()?;
        let head = head.trim_end();
        (!head.is_empty()).then(|| (head, u8::try_from(percent.min(100)).unwrap_or(100)))
    });
    match parsed {
        Some((head, percent)) => (head, Some(percent)),
        None => (text, None),
    }
}

/// The chantiers that still have a step to do or being done, in file order.
pub fn open_chantiers(markdown: &str) -> Vec<Chantier> {
    let mut chantiers: Vec<Chantier> = Vec::new();
    for line in markdown.lines() {
        if let Some(title) = heading(line) {
            chantiers.push(Chantier {
                title: title.to_owned(),
                steps: Vec::new(),
            });
        } else if let Some((marker, raw)) = step_line(line)
            && let Some(chantier) = chantiers.last_mut()
            && marker != 'x'
            && marker != 'X'
        {
            let (text, percent) = split_percent(raw);
            let doing = marker == '~';
            chantier.steps.push(ChantierStep {
                text: text.to_owned(),
                ticket: ticket_ref(text).map(str::to_owned),
                line: line.trim().to_owned(),
                position: chantier.steps.len(),
                state: if doing {
                    ChantierStepState::Doing
                } else {
                    ChantierStepState::Todo
                },
                percent: percent.filter(|_| doing),
            });
        }
    }
    chantiers.retain(|chantier| !chantier.steps.is_empty());
    chantiers
}

/// `markdown` without the first open step of a chantier titled `title` whose text is `text`; null when there is none.
pub fn without_step(markdown: &str, title: &str, text: &str) -> Option<String> {
    let mut current: Option<&str> = None;
    let mut found = false;
    let mut out = String::with_capacity(markdown.len());
    for line in markdown.split_inclusive('\n') {
        if let Some(section) = heading(line) {
            current = Some(section);
        } else if !found
            && current == Some(title)
            && let Some((marker, raw)) = step_line(line)
            && marker != 'x'
            && marker != 'X'
            && split_percent(raw).0 == text
        {
            found = true;
            continue;
        }
        out.push_str(line);
    }
    found.then_some(out)
}

/// `done` with `- [x] text` as the first step under the heading `## title`, newest first; a missing heading is added at
/// the end.
pub fn with_done_step(done: &str, title: &str, text: &str) -> String {
    let eol = if done.contains("\r\n") { "\r\n" } else { "\n" };
    let step = format!("- [x] {text}{eol}");
    let mut out = String::with_capacity(done.len() + step.len());
    let mut inserted = false;
    for line in done.split_inclusive('\n') {
        out.push_str(line);
        if !inserted && heading(line) == Some(title) {
            if !line.ends_with('\n') {
                out.push_str(eol);
            }
            out.push_str(&step);
            inserted = true;
        }
    }
    if !inserted {
        if !out.is_empty() {
            if !out.ends_with('\n') {
                out.push_str(eol);
            }
            out.push_str(eol);
        }
        out.push_str("## ");
        out.push_str(title);
        out.push_str(eol);
        out.push_str(&step);
    }
    out
}

/// `markdown` with the step line `line` back among the open steps of the chantier `title`: right after the open step now
/// at `position - 1` (before the first one for 0, after the last when there are fewer), or under a heading added at the
/// end when the chantier is gone.
pub fn with_step_restored(markdown: &str, title: &str, line: &str, position: usize) -> String {
    let eol = if markdown.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = markdown.split_inclusive('\n').map(str::to_owned).collect();
    if let Some(last) = lines.last_mut()
        && !last.ends_with('\n')
    {
        last.push_str(eol);
    }
    let mut current: Option<&str> = None;
    let mut heading_at = None;
    let mut opens = Vec::new();
    for (i, text) in lines.iter().enumerate() {
        if let Some(section) = heading(text) {
            if heading_at.is_some() {
                break;
            }
            current = Some(section);
            if section == title {
                heading_at = Some(i);
            }
        } else if current == Some(title)
            && let Some((marker, _)) = step_line(text)
            && marker != 'x'
            && marker != 'X'
        {
            opens.push(i);
        }
    }
    let after_heading = heading_at.map(|h| h + 1);
    let at = match position.checked_sub(1) {
        None => opens.first().copied().or(after_heading),
        Some(previous) => opens
            .get(previous)
            .or(opens.last())
            .map(|i| i + 1)
            .or(after_heading),
    };
    let new_line = format!("{line}{eol}");
    if let Some(i) = at {
        lines.insert(i, new_line);
    } else {
        if !lines.is_empty() {
            lines.push(eol.to_owned());
        }
        lines.push(format!("## {title}{eol}"));
        lines.push(new_line);
    }
    lines.concat()
}

/// `done` without the first `- [x] text` under the heading `## title`; null when there is none.
pub fn without_done_step(done: &str, title: &str, text: &str) -> Option<String> {
    let mut current: Option<&str> = None;
    let mut found = false;
    let mut out = String::with_capacity(done.len());
    for line in done.split_inclusive('\n') {
        if let Some(section) = heading(line) {
            current = Some(section);
        } else if !found
            && current == Some(title)
            && let Some((marker, raw)) = step_line(line)
            && (marker == 'x' || marker == 'X')
            && raw == text
        {
            found = true;
            continue;
        }
        out.push_str(line);
    }
    found.then_some(out)
}

/// Whether `line` is one step line of an open step whose text (percent apart) is `text`: what an Undo may write back.
pub fn is_open_step_line(line: &str, text: &str) -> bool {
    !line.contains('\n')
        && step_line(line).is_some_and(|(marker, raw)| {
            marker != 'x' && marker != 'X' && split_percent(raw).0 == text
        })
}
