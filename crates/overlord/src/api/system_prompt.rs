//! `GET /api/sessions/{id}/system-prompt`: the exact system prompt a live session's omp holds, `get_state`'s
//! `systemPrompt` blocks and `dumpTools`, every character under a labelled span.
//!
//! omp labels its own blocks when its `get_state` carries `systemPromptSources` (schema [`SOURCES_SCHEMA`]); Overlord
//! then only renames the two spans that are its own text ([`SpanKind::OverlordBrief`],
//! [`SpanKind::OverlordMcpInstructions`]). An omp without that field gets Overlord's exact labels alone: its session
//! prompt file and its MCP server's instructions, each found verbatim, the rest of each block one explicit
//! [`SpanKind::Unlabelled`] span. Nothing here parses omp's templates.
//!
//! Offsets are UTF-16 code units into the block's text, as omp's are and as a browser indexes a string.

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;
use utoipa::ToSchema;

use crate::omp::OVERLORD_SERVER;

/// The `systemPromptSources.schemaVersion` this reader takes; another is read as no sources.
pub const SOURCES_SCHEMA: u64 = 1;

/// omp's cut of one MCP server's instructions (`sdk.ts` `MAX_MCP_INSTRUCTIONS_LENGTH`), in UTF-16 units; past it omp
/// appends `\n[truncated]`.
const MCP_INSTRUCTIONS_CUT: usize = 4000;

/// A live session's system prompt, every block labelled.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionSystemPrompt {
    pub labelled_by: LabelledBy,
    /// `get_state`'s `systemPrompt`, in order: what the model receives as its system prompt.
    pub blocks: Vec<PromptBlock>,
    /// `get_state`'s `dumpTools`, in order: the tools the model is offered.
    pub tools: Vec<PromptTool>,
    /// What keeps the labels from being the whole truth; empty when nothing does.
    pub problems: Vec<PromptProblem>,
}

/// Who drew the spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LabelledBy {
    /// omp's own `systemPromptSources`, with Overlord's two texts renamed.
    Omp,
    /// The session's omp gave no usable `systemPromptSources`: only Overlord's own texts are labelled.
    Overlord,
}

/// One system prompt block and its spans.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct PromptBlock {
    pub text: String,
    /// Sorted by `start`, outer before inner; `spans[0]` covers the whole block. The innermost span holding a character
    /// labels it; of two equal ranges the later one is inner.
    pub spans: Vec<PromptSpan>,
}

/// A labelled range of a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PromptSpan {
    pub kind: SpanKind,
    /// A file path, a skill or rule name, an MCP server's name, an extension's path, or what the kind names.
    pub label: String,
    /// The file the text came from, when it came from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// UTF-16 offset of the first unit.
    pub start: usize,
    /// UTF-16 offset past the last unit.
    pub end: usize,
}

/// Where a span's text comes from: omp's `SystemPromptSourceKind` (schema 1), then Overlord's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SpanKind {
    /// omp's bundled base template, or its wrapper around a custom prompt.
    Base,
    /// A system prompt template file that replaced omp's.
    Template,
    /// `--system-prompt` or `SYSTEM.md` text inside block 0.
    CustomPrompt,
    /// The project block's own template text, and the MCP instructions header.
    ProjectContext,
    /// One eval prelude block.
    EvalPrelude,
    /// One context file (`AGENTS.md`, …).
    InstructionFiles,
    /// One skill catalog line.
    Skills,
    /// One rule.
    Rules,
    /// Tool descriptions inlined in block 0.
    ToolInventory,
    /// The mounted tool-command catalog in block 0.
    ToolCommands,
    MemoryInstructions,
    AutoLearn,
    McpToolRoutes,
    /// One MCP server's instructions, but Overlord's.
    McpInstructions,
    /// `--append-system-prompt` / `APPEND_SYSTEM.md` text, but Overlord's session prompt file.
    AppendPrompt,
    /// A file `@`-imported into the append or custom prompt.
    AtImport,
    /// The memory backend's recall block.
    MemoryRecall,
    /// Text an extension's `before_agent_start` handler injected.
    Extension,
    /// An SDK system prompt replacement.
    Sdk,
    /// Text omp's recorded sources do not account for.
    Unattributed,
    /// Overlord's session prompt file (common prompt, merge procedure, brief), passed as `--append-system-prompt`.
    OverlordBrief,
    /// Overlord's MCP server instructions for the session's role, as omp renders them (`### overlord\n…`).
    OverlordMcpInstructions,
    /// omp's text with no label: the session's omp gave no `systemPromptSources`.
    Unlabelled,
}

impl SpanKind {
    /// A kind only Overlord draws; omp sending one is a schema mismatch.
    const fn overlord_only(self) -> bool {
        matches!(
            self,
            SpanKind::OverlordBrief | SpanKind::OverlordMcpInstructions | SpanKind::Unlabelled
        )
    }
}

/// One tool the model is offered.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PromptTool {
    pub name: String,
    pub description: String,
    /// Its parameters' JSON schema, as omp sends it.
    #[schema(value_type = Object)]
    pub parameters: Value,
    pub origin: ToolOrigin,
    /// The extension file that registered it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The MCP server it comes from, as configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_server: Option<String>,
}

/// Where a tool comes from; `unknown` when omp gave no `systemPromptSources`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToolOrigin {
    Builtin,
    Extension,
    Mcp,
    Sdk,
    Unknown,
}

/// What keeps the labels from being the whole truth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PromptProblem {
    /// omp sent `systemPromptSources` that do not fit schema 1 or its blocks and tools: Overlord labelled instead.
    SourcesUnreadable { detail: String },
    /// The session prompt file's text is not verbatim in the prompt: written again since the session started, `@`-expanded,
    /// or gone.
    BriefNotVerbatim { path: String },
    /// The session prompt file holds an `@path` token, which omp replaces by that file's text when it exists.
    BriefAtImport {
        path: String,
        /// 1-based.
        line: usize,
        token: String,
    },
    /// Overlord's MCP instructions are not in the prompt: its server did not connect.
    McpInstructionsNotFound { server: String },
}

/// Overlord's own texts in a session's prompt, as it wrote and serves them.
#[derive(Debug, Clone, Copy)]
pub struct OverlordTexts<'a> {
    /// The session prompt file, as passed to `--append-system-prompt`.
    pub brief_path: &'a str,
    /// Its text now; `None` when it is gone.
    pub brief: Option<&'a str>,
    /// What overlordd's MCP `initialize` answers the session's role.
    pub mcp_instructions: &'a str,
}

/// The part of `get_state` this reads.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OmpState {
    system_prompt: Vec<String>,
    dump_tools: Vec<OmpTool>,
    system_prompt_sources: Option<Value>,
}

#[derive(Deserialize)]
struct OmpTool {
    name: String,
    description: String,
    #[serde(default)]
    parameters: Value,
}

/// `get_state.systemPromptSources`, schema 1.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OmpSources {
    schema_version: u64,
    blocks: Vec<OmpBlockSources>,
    tools: Vec<OmpToolSource>,
}

#[derive(Deserialize)]
struct OmpBlockSources {
    spans: Vec<PromptSpan>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OmpToolSource {
    name: String,
    origin: ToolOrigin,
    path: Option<String>,
    mcp_server: Option<String>,
}

/// `get_state`'s answer `data` labelled; `Err` when it carries no `systemPrompt` or `dumpTools` to label.
pub fn label_system_prompt(
    state: &Value,
    ours: &OverlordTexts<'_>,
) -> Result<SessionSystemPrompt, String> {
    let state = OmpState::deserialize(state).map_err(|why| why.to_string())?;
    let mut problems = at_imports(ours);
    let omp = match &state.system_prompt_sources {
        None => None,
        Some(raw) => match omp_labels(raw, &state, ours) {
            Ok(labelled) => Some(labelled),
            Err(detail) => {
                problems.push(PromptProblem::SourcesUnreadable { detail });
                None
            }
        },
    };
    let (labelled_by, blocks, tools) = match omp {
        Some((blocks, tools)) => (LabelledBy::Omp, blocks, tools),
        None => (
            LabelledBy::Overlord,
            overlord_labels(&state.system_prompt, ours),
            state
                .dump_tools
                .into_iter()
                .map(|t| PromptTool {
                    name: t.name,
                    description: t.description,
                    parameters: t.parameters,
                    origin: ToolOrigin::Unknown,
                    path: None,
                    mcp_server: None,
                })
                .collect(),
        ),
    };
    problems.extend(missing_texts(&blocks, ours));
    Ok(SessionSystemPrompt {
        labelled_by,
        blocks,
        tools,
        problems,
    })
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// omp's spans, checked against the blocks and tools they label, with Overlord's two texts renamed.
fn omp_labels(
    raw: &Value,
    state: &OmpState,
    ours: &OverlordTexts<'_>,
) -> Result<(Vec<PromptBlock>, Vec<PromptTool>), String> {
    let sources = OmpSources::deserialize(raw).map_err(|why| why.to_string())?;
    if sources.schema_version != SOURCES_SCHEMA {
        return Err(format!(
            "schemaVersion {} where {SOURCES_SCHEMA} is read",
            sources.schema_version
        ));
    }
    if sources.blocks.len() != state.system_prompt.len() {
        return Err(format!(
            "{} span lists for {} blocks",
            sources.blocks.len(),
            state.system_prompt.len()
        ));
    }
    if sources.tools.len() != state.dump_tools.len() {
        return Err(format!(
            "{} tool origins for {} tools",
            sources.tools.len(),
            state.dump_tools.len()
        ));
    }
    Ok((
        labelled_blocks(&state.system_prompt, sources.blocks, ours)?,
        labelled_tools(&state.dump_tools, sources.tools)?,
    ))
}

/// The blocks with omp's spans, each span checked to fit its block and to be omp's, Overlord's two texts renamed.
fn labelled_blocks(
    texts: &[String],
    sources: Vec<OmpBlockSources>,
    ours: &OverlordTexts<'_>,
) -> Result<Vec<PromptBlock>, String> {
    let mut blocks = Vec::with_capacity(sources.len());
    for (i, (text, block)) in texts.iter().zip(sources).enumerate() {
        let len = utf16_len(text);
        let mut spans = block.spans;
        for span in &mut spans {
            if span.kind.overlord_only() {
                return Err(format!(
                    "block {i}: kind {:?} is Overlord's, not omp's",
                    span.kind
                ));
            }
            if span.start > span.end || span.end > len {
                return Err(format!(
                    "block {i}: span {}..{} outside 0..{len}",
                    span.start, span.end
                ));
            }
            if span.kind == SpanKind::AppendPrompt && span.path.as_deref() == Some(ours.brief_path)
            {
                span.kind = SpanKind::OverlordBrief;
            } else if span.kind == SpanKind::McpInstructions && span.label == OVERLORD_SERVER {
                span.kind = SpanKind::OverlordMcpInstructions;
            }
        }
        blocks.push(PromptBlock {
            text: text.clone(),
            spans,
        });
    }
    Ok(blocks)
}

/// The tools with their origins, each origin checked to name the tool beside it.
fn labelled_tools(
    tools: &[OmpTool],
    sources: Vec<OmpToolSource>,
) -> Result<Vec<PromptTool>, String> {
    let mut labelled = Vec::with_capacity(sources.len());
    for (tool, source) in tools.iter().zip(sources) {
        if tool.name != source.name {
            return Err(format!(
                "tool origin {:?} beside tool {:?}",
                source.name, tool.name
            ));
        }
        labelled.push(PromptTool {
            name: tool.name.clone(),
            description: tool.description.clone(),
            parameters: tool.parameters.clone(),
            origin: source.origin,
            path: source.path,
            mcp_server: source.mcp_server,
        });
    }
    Ok(labelled)
}

/// How omp renders Overlord's MCP instructions in the append slot: `### <server>\n<text>`, the text cut at
/// [`MCP_INSTRUCTIONS_CUT`] UTF-16 units and then `\n[truncated]`.
fn rendered_mcp_instructions(instructions: &str) -> String {
    let units: Vec<u16> = instructions.encode_utf16().collect();
    match units.get(..MCP_INSTRUCTIONS_CUT) {
        Some(head) if units.len() > MCP_INSTRUCTIONS_CUT => format!(
            "### {OVERLORD_SERVER}\n{}\n[truncated]",
            String::from_utf16_lossy(head)
        ),
        _ => format!("### {OVERLORD_SERVER}\n{instructions}"),
    }
}

/// The last block holding `needle`, and its UTF-16 range there.
fn find_last(blocks: &[String], needle: &str) -> Option<(usize, usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    blocks.iter().enumerate().rev().find_map(|(i, text)| {
        let at = text.rfind(needle)?;
        let start = text.get(..at).map_or(0, utf16_len);
        Some((i, start, start + utf16_len(needle)))
    })
}

/// Each block under one [`SpanKind::Unlabelled`] span, and Overlord's two texts found verbatim inside. The session prompt
/// file is matched without its surrounding whitespace, which omp's template render trims.
fn overlord_labels(blocks: &[String], ours: &OverlordTexts<'_>) -> Vec<PromptBlock> {
    let mut labelled: Vec<PromptBlock> = blocks
        .iter()
        .map(|text| PromptBlock {
            text: text.clone(),
            spans: vec![PromptSpan {
                kind: SpanKind::Unlabelled,
                label: "omp".to_owned(),
                path: None,
                start: 0,
                end: utf16_len(text),
            }],
        })
        .collect();
    let found = [
        ours.brief
            .and_then(|b| find_last(blocks, b.trim()))
            .map(|at| {
                (
                    at,
                    SpanKind::OverlordBrief,
                    "overlord session prompt",
                    Some(ours.brief_path),
                )
            }),
        find_last(blocks, &rendered_mcp_instructions(ours.mcp_instructions))
            .map(|at| (at, SpanKind::OverlordMcpInstructions, OVERLORD_SERVER, None)),
    ];
    for ((i, start, end), kind, label, path) in found.into_iter().flatten() {
        if let Some(block) = labelled.get_mut(i) {
            block.spans.push(PromptSpan {
                kind,
                label: label.to_owned(),
                path: path.map(str::to_owned),
                start,
                end,
            });
        }
    }
    for block in &mut labelled {
        block.spans.sort_by_key(|s| s.start);
    }
    labelled
}

/// Overlord's texts the labels do not show as they are now.
fn missing_texts(blocks: &[PromptBlock], ours: &OverlordTexts<'_>) -> Vec<PromptProblem> {
    let mut problems = Vec::new();
    let brief_span = blocks.iter().find_map(|b| {
        b.spans
            .iter()
            .find(|s| s.kind == SpanKind::OverlordBrief)
            .map(|s| (b, s))
    });
    let verbatim = match (brief_span, ours.brief) {
        (Some((block, span)), Some(brief)) => {
            let units: Vec<u16> = block.text.encode_utf16().collect();
            units
                .get(span.start..span.end)
                .is_some_and(|text| String::from_utf16_lossy(text).trim() == brief.trim())
        }
        _ => false,
    };
    if !verbatim {
        problems.push(PromptProblem::BriefNotVerbatim {
            path: ours.brief_path.to_owned(),
        });
    }
    if !blocks
        .iter()
        .flat_map(|b| &b.spans)
        .any(|s| s.kind == SpanKind::OverlordMcpInstructions)
    {
        problems.push(PromptProblem::McpInstructionsNotFound {
            server: OVERLORD_SERVER.to_owned(),
        });
    }
    problems
}

/// omp's `@`-import candidate (`discovery/at-imports.ts` `AT_IMPORT_REGEX`): at a line's start or after a space or tab.
#[expect(
    clippy::expect_used,
    reason = "a constant pattern, compiled by at_path_tokens_omp_would_expand_are_named_and_code_is_skipped"
)]
static AT_IMPORT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|[ \t])@([./~A-Za-z0-9_-](?:\\ |[^\s])*)").expect("the @-import pattern")
});

/// A fence line's mark and length, as omp's `matchFence` reads one: three or more backticks or tildes after indentation.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let rest = line.trim_start_matches([' ', '\t']);
    let mark = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let len = rest.chars().take_while(|c| *c == mark).count();
    (len >= 3).then_some((mark, len))
}

/// omp's `isInsideInlineCode`: an odd count of backtick runs before byte `at`.
fn inside_inline_code(line: &str, at: usize) -> bool {
    let bytes = line.as_bytes();
    let (mut inside, mut i) = (false, 0);
    while i < at {
        match bytes.get(i) {
            Some(b'`') => {
                while bytes.get(i) == Some(&b'`') {
                    i += 1;
                }
                inside = !inside;
            }
            Some(_) => i += 1,
            None => break,
        }
    }
    inside
}

/// Every `@path` token of the session prompt file omp's append-prompt expansion would replace, outside fenced and inline
/// code, trailing punctuation dropped as omp drops it.
fn at_imports(ours: &OverlordTexts<'_>) -> Vec<PromptProblem> {
    let Some(brief) = ours.brief else {
        return Vec::new();
    };
    let mut fence: Option<(char, usize)> = None;
    let mut problems = Vec::new();
    for (n, line) in brief.split('\n').enumerate() {
        match (fence, fence_of(line)) {
            (None, Some(open)) => {
                fence = Some(open);
                continue;
            }
            (Some((mark, len)), Some((m, l))) if m == mark && l >= len => {
                fence = None;
                continue;
            }
            (Some(_), _) => continue,
            (None, None) => {}
        }
        for caps in AT_IMPORT.captures_iter(line) {
            let (Some(lead), Some(token)) = (caps.get(1), caps.get(2)) else {
                continue;
            };
            if inside_inline_code(line, lead.end()) {
                continue;
            }
            let token = token
                .as_str()
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'']);
            if !token.is_empty() {
                problems.push(PromptProblem::BriefAtImport {
                    path: ours.brief_path.to_owned(),
                    line: n + 1,
                    token: format!("@{token}"),
                });
            }
        }
    }
    problems
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A synthetic `get_state` (`systemPrompt` and `dumpTools` only) shaped like a worker session's, and its
    /// session prompt file.
    const STATE: &str = include_str!("../../tests/fixtures/omp-get-state/state.json");
    const BRIEF: &str = include_str!("../../tests/fixtures/omp-get-state/brief.md");
    const BRIEF_PATH: &str = "/var/lib/overlord/.local/state/overlord/briefs/perso-overlord/sessions/fluffy-meitner-38ea.md";

    fn state() -> Value {
        serde_json::from_str(STATE).unwrap()
    }

    fn ours(brief: Option<&str>) -> OverlordTexts<'_> {
        OverlordTexts {
            brief_path: BRIEF_PATH,
            brief,
            mcp_instructions: crate::cli::tools::Role::Builder.instructions(),
        }
    }

    fn text_of(block: &PromptBlock, span: &PromptSpan) -> String {
        let units: Vec<u16> = block.text.encode_utf16().collect();
        String::from_utf16_lossy(&units[span.start..span.end])
    }

    fn spans_of(labelled: &SessionSystemPrompt, kind: SpanKind) -> Vec<(usize, PromptSpan)> {
        labelled
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(i, b)| b.spans.iter().map(move |s| (i, s.clone())))
            .filter(|(_, s)| s.kind == kind)
            .collect()
    }

    #[test]
    fn an_omp_without_sources_gets_overlord_s_two_texts_labelled_and_the_rest_unlabelled() {
        let labelled = label_system_prompt(&state(), &ours(Some(BRIEF))).unwrap();
        assert_eq!(labelled.labelled_by, LabelledBy::Overlord);
        assert_eq!(labelled.problems, vec![]);
        assert_eq!(labelled.blocks.len(), 5);
        for block in &labelled.blocks {
            assert_eq!(block.spans[0].kind, SpanKind::Unlabelled);
            assert_eq!(
                (block.spans[0].start, block.spans[0].end),
                (0, utf16_len(&block.text))
            );
        }
        let brief = spans_of(&labelled, SpanKind::OverlordBrief);
        assert_eq!(brief.len(), 1);
        let (i, span) = &brief[0];
        assert_eq!(*i, 4, "the append slot closes the project block");
        assert_eq!(text_of(&labelled.blocks[*i], span), BRIEF.trim());
        assert_eq!(span.path.as_deref(), Some(BRIEF_PATH));
        let mcp = spans_of(&labelled, SpanKind::OverlordMcpInstructions);
        assert_eq!(mcp.len(), 1);
        let (i, span) = &mcp[0];
        assert_eq!(
            text_of(&labelled.blocks[*i], span),
            format!(
                "### overlord\n{}",
                crate::cli::tools::Role::Builder.instructions()
            )
        );
        assert!(
            span.end <= brief[0].1.start,
            "omp puts MCP instructions before the user append"
        );
        assert_eq!(labelled.tools.len(), 13);
        assert_eq!(labelled.tools[0].name, "read");
        assert!(
            labelled
                .tools
                .iter()
                .all(|t| t.origin == ToolOrigin::Unknown)
        );
        assert!(labelled.tools[0].parameters.is_object());
    }

    #[test]
    fn a_brief_written_again_since_the_start_or_gone_is_named_not_labelled() {
        let changed = format!("{BRIEF}\n<rule id=\"new\">x</rule>");
        for brief in [Some(changed.as_str()), None] {
            let labelled = label_system_prompt(&state(), &ours(brief)).unwrap();
            assert_eq!(spans_of(&labelled, SpanKind::OverlordBrief), vec![]);
            assert_eq!(
                labelled.problems,
                vec![PromptProblem::BriefNotVerbatim {
                    path: BRIEF_PATH.to_owned()
                }]
            );
        }
    }

    #[test]
    fn instructions_of_another_role_are_not_found_in_a_builder_s_prompt() {
        let labelled = label_system_prompt(
            &state(),
            &OverlordTexts {
                mcp_instructions: crate::cli::tools::Role::Reviewer.instructions(),
                ..ours(Some(BRIEF))
            },
        )
        .unwrap();
        assert_eq!(
            labelled.problems,
            vec![PromptProblem::McpInstructionsNotFound {
                server: "overlord".to_owned()
            }]
        );
    }

    #[test]
    fn mcp_instructions_past_omp_s_cut_are_matched_as_omp_cuts_them() {
        let long = "é".repeat(MCP_INSTRUCTIONS_CUT + 5);
        let rendered = rendered_mcp_instructions(&long);
        assert_eq!(
            rendered,
            format!(
                "### overlord\n{}\n[truncated]",
                "é".repeat(MCP_INSTRUCTIONS_CUT)
            )
        );
        let blocks = vec!["base".to_owned(), format!("head\n\n{rendered}\n\ntail")];
        let labelled = overlord_labels(
            &blocks,
            &OverlordTexts {
                brief_path: "/b.md",
                brief: None,
                mcp_instructions: &long,
            },
        );
        let span = &labelled[1].spans[1];
        assert_eq!(span.kind, SpanKind::OverlordMcpInstructions);
        assert_eq!(text_of(&labelled[1], span), rendered);
    }

    #[test]
    fn offsets_count_utf16_units_past_non_ascii_text() {
        let blocks = vec!["→ 😀 ### overlord\nhi".to_owned()];
        let labelled = overlord_labels(
            &blocks,
            &OverlordTexts {
                brief_path: "/b.md",
                brief: None,
                mcp_instructions: "hi",
            },
        );
        let span = &labelled[0].spans[1];
        assert_eq!((span.start, span.end), (5, 20));
    }

    /// omp's sources over the captured blocks: one span per block, the append prompt and Overlord's MCP instructions
    /// where Overlord found them.
    fn with_sources(state: &mut Value) {
        let labelled = label_system_prompt(state, &ours(Some(BRIEF))).unwrap();
        let blocks: Vec<Value> = labelled
            .blocks
            .iter()
            .map(|b| {
                let mut spans = vec![json!({
                    "kind": "base", "label": "omp system prompt", "start": 0, "end": b.spans[0].end
                })];
                for s in &b.spans[1..] {
                    spans.push(match s.kind {
                        SpanKind::OverlordBrief => json!({
                            "kind": "append-prompt", "label": BRIEF_PATH, "path": BRIEF_PATH,
                            "start": s.start, "end": s.end
                        }),
                        _ => json!({
                            "kind": "mcp-instructions", "label": "overlord", "start": s.start, "end": s.end
                        }),
                    });
                }
                json!({ "spans": spans })
            })
            .collect();
        let tools: Vec<Value> = labelled
            .tools
            .iter()
            .map(|t| json!({ "name": t.name, "origin": "builtin" }))
            .collect();
        state["systemPromptSources"] =
            json!({ "schemaVersion": 1, "blocks": blocks, "tools": tools });
    }

    #[test]
    fn omp_s_sources_win_and_overlord_renames_its_own_two_spans() {
        let mut state = state();
        with_sources(&mut state);
        state["systemPromptSources"]["tools"][1] =
            json!({ "name": "bash", "origin": "extension", "path": "/x/ext.ts" });
        let labelled = label_system_prompt(&state, &ours(Some(BRIEF))).unwrap();
        assert_eq!(labelled.labelled_by, LabelledBy::Omp);
        assert_eq!(labelled.problems, vec![]);
        assert_eq!(labelled.blocks[0].spans[0].kind, SpanKind::Base);
        let brief = spans_of(&labelled, SpanKind::OverlordBrief);
        assert_eq!(brief.len(), 1);
        assert_eq!(brief[0].1.label, BRIEF_PATH, "omp's label is kept");
        assert_eq!(
            spans_of(&labelled, SpanKind::OverlordMcpInstructions).len(),
            1
        );
        assert_eq!(spans_of(&labelled, SpanKind::AppendPrompt), vec![]);
        assert_eq!(labelled.tools[0].origin, ToolOrigin::Builtin);
        assert_eq!(labelled.tools[1].origin, ToolOrigin::Extension);
        assert_eq!(labelled.tools[1].path.as_deref(), Some("/x/ext.ts"));
    }

    #[test]
    fn another_append_file_and_another_server_keep_omp_s_kinds() {
        let blocks = vec!["### other\nx\n\ny".to_owned()];
        let state = json!({
            "systemPrompt": blocks,
            "dumpTools": [],
            "systemPromptSources": { "schemaVersion": 1, "tools": [], "blocks": [{ "spans": [
                { "kind": "project-context", "label": "omp project context", "start": 0, "end": 14 },
                { "kind": "mcp-instructions", "label": "other", "start": 0, "end": 11 },
                { "kind": "append-prompt", "label": "/u.md", "path": "/u.md", "start": 13, "end": 14 }
            ]}]}
        });
        let labelled = label_system_prompt(&state, &ours(None)).unwrap();
        let kinds: Vec<SpanKind> = labelled.blocks[0].spans.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                SpanKind::ProjectContext,
                SpanKind::McpInstructions,
                SpanKind::AppendPrompt
            ]
        );
        assert_eq!(
            labelled.problems,
            vec![
                PromptProblem::BriefNotVerbatim {
                    path: BRIEF_PATH.to_owned()
                },
                PromptProblem::McpInstructionsNotFound {
                    server: "overlord".to_owned()
                },
            ]
        );
    }

    #[test]
    fn sources_that_do_not_fit_fall_back_to_overlord_s_labels_and_say_why() {
        type Break = fn(&mut Value);
        let cases: [(Break, &str); 7] = [
            (
                |s| s["systemPromptSources"]["schemaVersion"] = json!(2),
                "schemaVersion 2 where 1 is read",
            ),
            (
                |s| {
                    s["systemPromptSources"]["blocks"]
                        .as_array_mut()
                        .unwrap()
                        .pop();
                },
                "4 span lists for 5 blocks",
            ),
            (
                |s| {
                    s["systemPromptSources"]["tools"]
                        .as_array_mut()
                        .unwrap()
                        .pop();
                },
                "12 tool origins for 13 tools",
            ),
            (
                |s| s["systemPromptSources"]["tools"][0]["name"] = json!("bash"),
                "tool origin \"bash\" beside tool \"read\"",
            ),
            (
                |s| s["systemPromptSources"]["blocks"][1]["spans"][0]["end"] = json!(1_000_000),
                "block 1: span 0..1000000 outside 0..1418",
            ),
            (
                |s| s["systemPromptSources"]["blocks"][1]["spans"][0]["kind"] = json!("unlabelled"),
                "block 1: kind Unlabelled is Overlord's, not omp's",
            ),
            (
                |s| s["systemPromptSources"]["blocks"][1]["spans"][0]["kind"] = json!("newer"),
                "unknown variant `newer`",
            ),
        ];
        for (break_it, why) in cases {
            let mut state = state();
            with_sources(&mut state);
            break_it(&mut state);
            let labelled = label_system_prompt(&state, &ours(Some(BRIEF))).unwrap();
            assert_eq!(labelled.labelled_by, LabelledBy::Overlord, "{why}");
            let [PromptProblem::SourcesUnreadable { detail }] = labelled.problems.as_slice() else {
                panic!("{why}: {:?}", labelled.problems);
            };
            assert!(detail.contains(why), "{detail} does not say {why}");
            assert_eq!(spans_of(&labelled, SpanKind::OverlordBrief).len(), 1);
        }
    }

    #[test]
    fn a_state_without_a_system_prompt_is_refused() {
        let why = label_system_prompt(&json!({ "model": null }), &ours(None)).unwrap_err();
        assert!(why.contains("systemPrompt"), "{why}");
    }

    #[test]
    fn at_path_tokens_omp_would_expand_are_named_and_code_is_skipped() {
        let brief =
            "start @docs/a.md.\nmail me@x.org\n`@not/this` and @this\n```\n@fenced\n```\n@last";
        let found = at_imports(&OverlordTexts {
            brief_path: "/b.md",
            brief: Some(brief),
            mcp_instructions: "",
        });
        let tokens: Vec<(usize, String)> = found
            .into_iter()
            .map(|p| match p {
                PromptProblem::BriefAtImport { line, token, .. } => (line, token),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            tokens,
            [
                (1, "@docs/a.md".to_owned()),
                (3, "@this".to_owned()),
                (7, "@last".to_owned())
            ]
        );
    }

    #[test]
    fn the_captured_brief_holds_no_at_path_token() {
        assert_eq!(at_imports(&ours(Some(BRIEF))), vec![]);
    }
}
