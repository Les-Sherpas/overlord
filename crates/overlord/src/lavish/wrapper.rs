//! What `overlord lavish` prints of its own around lavish-axi's output: the design block that puts Overlord's look
//! before lavish's guidance, and (next to it) the help preamble and the refusals.

/// Overlord's design guidance for an artifact, printed before lavish's own by `overlord lavish design` and `playbook`.
pub const DESIGN_BLOCK: &str = include_str!("../../../../packaging/lavish/design-block.md");

/// The line between the block and lavish's guidance.
pub const RULE: &str = "---";

/// The block, a rule line, then lavish's output.
pub fn with_block(lavish_output: &str) -> String {
    format!("{}\n\n{RULE}\n\n{lavish_output}", DESIGN_BLOCK.trim_end())
}

/// What `overlord lavish --help` and `<command> --help` print before lavish's own help.
pub const HELP_PREAMBLE: &str = "overlord lavish publishes HTML artifacts to Overlord's web app, and runs the pinned lavish-axi behind it.\nOverlord replaces `poll`, `reply`, `share`, `stop`, `setup` and `server`: `overlord lavish <html-file>` publishes, and the user's feedback arrives as messages in your chat.\nBelow is lavish-axi's own help: read `lavish-axi …` in it as `overlord lavish …`.\n";

/// lavish-axi's command words.
pub const COMMANDS: [&str; 12] = [
    "open",
    "poll",
    "reply",
    "end",
    "stop",
    "playbook",
    "design",
    "setup",
    "server",
    "export",
    "share",
    "libraries",
];

/// What `overlord lavish` will not run, and why: each exits 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// `poll`, `reply`: lavish's feedback loop.
    Feedback,
    /// `share`: publishes to ht-ml.app.
    Share,
    /// `stop`, `setup`, `server`: overlordd runs the server.
    Server,
}

impl Refusal {
    pub fn text(self) -> &'static str {
        match self {
            Refusal::Feedback => {
                "Overlord delivers the user's feedback as messages in your chat; answer there."
            }
            Refusal::Share => {
                "`share` publishes the artifact to a third-party host (ht-ml.app), which Overlord does not do."
            }
            Refusal::Server => {
                "overlordd runs the server and hooks are not used: `overlord lavish <html-file>` is all there is to start."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use regex::Regex;

    use super::*;

    /// The fenced HTML snippets of the block's recipes.
    fn snippets() -> Vec<&'static str> {
        DESIGN_BLOCK
            .split("```html\n")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .collect()
    }

    #[test]
    fn the_block_says_what_the_spec_lists_in_that_order() {
        let mut from = 0;
        for marker in [
            "This supersedes lavish's design guidance below wherever they disagree. The artifact opens inside Overlord, so design it from Overlord's DESIGN.md.",
            "`data-theme=\"overlord\"`",
            "daisyUI semantic classes",
            "`font-family`",
            "`text-xs` to `text-2xl`",
            "4px scale",
            "No emoji",
            "`data-lavish-whiteboard`",
            "## Recipes",
            "### Comparison cards",
            "### Table",
            "### Option form",
            "### Diagram",
            "### Code block",
            "## Keep lavish's functional rules",
            "`overlord lavish playbook input`",
            "`data-lavish-question`",
            "`window.lavish.queuePrompt`",
            "390 px",
            "Publish with `overlord lavish <file>`; feedback arrives in your chat.",
        ] {
            let at = DESIGN_BLOCK[from..]
                .find(marker)
                .unwrap_or_else(|| panic!("the block lacks, or has out of order: {marker}"));
            from += at + marker.len();
        }
    }

    #[test]
    fn every_recipe_obeys_the_rules_it_states() {
        let snippets = snippets();
        assert_eq!(snippets.len(), 5, "one snippet per recipe");
        let forbidden = [
            ("a hex colour", Regex::new(r"#[0-9a-fA-F]{3,8}\b").unwrap()),
            ("rgb()", Regex::new(r"rgba?\(").unwrap()),
            ("hsl()", Regex::new(r"hsla?\(").unwrap()),
            ("a gradient", Regex::new(r"gradient").unwrap()),
            ("a font-family", Regex::new(r"font-family").unwrap()),
            (
                "a font link or import",
                Regex::new(r"<link|@import").unwrap(),
            ),
            (
                "an arbitrary size",
                Regex::new(r"text-\[|rounded-\[|p-\[").unwrap(),
            ),
            (
                "a text size beyond text-2xl",
                Regex::new(r"text-(3|4|5|6|7|8|9)xl").unwrap(),
            ),
            ("the whiteboard", Regex::new(r"whiteboard|mermaid").unwrap()),
        ];
        for snippet in snippets {
            for (what, pattern) in &forbidden {
                assert!(
                    !pattern.is_match(snippet),
                    "a recipe has {what}:\n{snippet}"
                );
            }
        }
    }

    #[test]
    fn the_block_holds_no_emoji() {
        let emoji = |c: char| matches!(u32::from(c), 0x1F300..=0x1FAFF | 0x2600..=0x27BF | 0x2B50 | 0x2B55 | 0xFE0F);
        assert_eq!(DESIGN_BLOCK.chars().find(|c| emoji(*c)), None);
    }

    #[test]
    fn the_block_goes_before_lavishs_output_under_a_rule_line() {
        let out = with_block("design:\n  summary: x\n");
        assert!(out.starts_with("# Overlord's look for lavish artifacts"));
        assert!(out.ends_with("\n\n---\n\ndesign:\n  summary: x\n"), "{out}");
        assert_eq!(out.matches("\n---\n").count(), 1);
    }

    #[test]
    fn the_preamble_is_three_lines_naming_what_overlord_replaces() {
        assert_eq!(HELP_PREAMBLE.lines().count(), 3);
        assert!(HELP_PREAMBLE.contains("poll") && HELP_PREAMBLE.contains("messages in your chat"));
        assert!(HELP_PREAMBLE.ends_with('\n'));
    }

    #[test]
    fn every_refusal_says_what_to_do_instead() {
        assert_eq!(
            Refusal::Feedback.text(),
            "Overlord delivers the user's feedback as messages in your chat; answer there."
        );
        assert!(Refusal::Share.text().contains("third-party host"));
        assert!(Refusal::Server.text().contains("overlordd runs the server"));
        assert!(Refusal::Server.text().contains("hooks are not used"));
    }
}
