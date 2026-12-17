//! The merge guard's shell front end: structure only, nothing runs. brush-parser reads the text as bash does; this
//! module keeps of its tree what decides which program a command line starts and with which arguments — quoting,
//! parameters, command substitutions, heredocs, pipes, function definitions — and drops what does not (reserved
//! words, comments, the redirections that neither read nor write a file).
//!
//! Text brush-parser cannot read is refused (`ParseError::Syntax`), never read as literal words, except the word of a
//! parameter default (`${X:-word}`) that is no command line, which bash reads as one word. A compound command's
//! header is kept as a command of its own (`for x in a b`, `case $x in pat`, `[[ … ]]`, `(( … ))`), so the
//! substitutions bash runs in it are checked. Not evaluated: globbing, brace and arithmetic expansion.
//!
//! brush-parser has no step or time budget, so the one here counts tokens and tree nodes as steps, reads the clock
//! between its calls (which cannot be stopped midway), and measures how deep a text nests before handing it over:
//! its parser recurses once per level, and a text nested past `BRUSH_DEPTH` is refused rather than allowed to
//! overflow the stack. A top-level parse runs on a thread with `BRUSH_STACK` of stack, room for far more levels than
//! `BRUSH_DEPTH`, should a nesting form escape the count. A command's `piped_from` is shared (`Arc`), so a long
//! pipeline stays linear in size.

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use brush_parser::ast::{
    self, CommandPrefixOrSuffixItem, CompoundCommand, CompoundList, ExtendedTestExpr,
    IoFileRedirectKind, IoFileRedirectTarget, IoRedirect, Pipeline, SubshellCommand,
};
use brush_parser::word::{
    self, DoubleQuotedTextKind, Parameter, ParameterExpr, ParameterTestType, TildeExpr, WordPiece,
    WordPieceWithSource,
};
use brush_parser::{ParserImpl, ParserOptions, Token, TokenizerError};
use serde::{Deserialize, Serialize};

use super::rules::context::OPAQUE;

/// `${NAME<op><word>}`'s operator: the default, assign, alternate and error forms with and without `:`, or `Other`
/// for what this parser does not evaluate (`#`, `%`, `/`, offsets, case changes, `${#X}`, indirection, an indexed
/// name, and an arithmetic expansion that holds a substitution, named `((`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamOp {
    ColonDash,
    Dash,
    ColonEq,
    Eq,
    ColonPlus,
    Plus,
    ColonQuestion,
    Question,
    Other,
}

/// A piece of a word: literal text, a parameter (`$X`, `${X}`, `${X:-word}`, `$1`, `$@`), or a command substitution;
/// `proc_` marks a process substitution (`<(…)`, `>(…)`), which stands for a file its commands read or write.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Segment {
    Lit {
        text: String,
        quoted: bool,
    },
    Param {
        name: String,
        quoted: bool,
        op: Option<ParamOp>,
        /// The operator's word, parsed; for `Other`, only the parameters and substitutions in it.
        arg: Option<Box<Script>>,
    },
    Sub {
        script: Box<Script>,
        quoted: bool,
        proc_: bool,
    },
}

pub(crate) type Word = Vec<Segment>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub words: Vec<Word>,
    /// A heredoc body, raw.
    pub stdin: Option<String>,
    /// A here-string (`<<< word`).
    pub herestring: Option<Word>,
    /// The command whose output this one reads (`a | b`: b's is a).
    #[serde(with = "shared_command")]
    pub piped_from: Option<Arc<Command>>,
    /// The function whose body this command is part of, or `None` at top level.
    pub in_function: Option<String>,
    /// The files its redirections write: `>`, `>>`, `>|`, `&>`, `&>>`, `<>`, and `>&word` for a file, not an fd.
    pub writes: Vec<Word>,
    /// What its `<` redirections read on stdin: a file or a `<(…)`; a loop's `done < …` feeds its condition command.
    pub reads: Vec<Word>,
}

/// A pipeline's chain is let go link by link: a recursive drop of a long one would run out of stack.
impl Drop for Command {
    fn drop(&mut self) {
        let mut next = self.piped_from.take();
        while let Some(link) = next {
            next = match Arc::try_unwrap(link) {
                Ok(mut command) => command.piped_from.take(),
                Err(_) => None,
            };
        }
    }
}

/// `piped_from` as the command itself (JSON has no sharing).
mod shared_command {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::Command;

    #[expect(
        clippy::ref_option,
        reason = "serde's `with` hands the field by reference"
    )]
    pub fn serialize<S: Serializer>(
        value: &Option<Arc<Command>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_deref().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Arc<Command>>, D::Error> {
        Ok(Option::<Command>::deserialize(deserializer)?.map(Arc::new))
    }
}

/// A parsed text: its commands in order, function bodies included, and the functions it defines (a redefinition
/// replaces the body in place).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Script {
    pub commands: Vec<Command>,
    pub functions: Vec<(String, Vec<Command>)>,
}

/// The bounds one parse runs within, its nested substitutions included; `None` takes the default.
#[derive(Clone, Copy, Debug, Default)]
pub struct ParseLimits {
    /// Tokens and tree nodes read.
    pub steps: Option<u64>,
    pub ms: Option<u64>,
    /// Levels nested in one another: substitutions and compound commands.
    pub depth: Option<u64>,
}

/// Which bound a parse passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Steps,
    Ms,
    Depth,
    /// The text's length in bytes.
    Length,
}

impl LimitKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LimitKind::Steps => "steps",
            LimitKind::Ms => "ms",
            LimitKind::Depth => "depth",
            LimitKind::Length => "length",
        }
    }
}

/// A parse past one of its bounds: the guard refuses the command rather than let it through unread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseLimit {
    pub limit: LimitKind,
    pub bound: u64,
}

impl fmt::Display for ParseLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the parse passed its {} bound ({})",
            self.limit.as_str(),
            self.bound
        )
    }
}

/// A text the guard could not read, which it refuses: a parse past one of its bounds, text brush-parser does not
/// parse (bash syntax it rejects or does not read) with its message, or a parse whose thread failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    Limit(ParseLimit),
    Syntax(String),
    Thread(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Limit(limit) => limit.fmt(f),
            ParseError::Syntax(message) => write!(f, "the command does not parse ({message})"),
            ParseError::Thread(message) => write!(f, "the parser failed ({message})"),
        }
    }
}

impl std::error::Error for ParseError {}

impl From<ParseLimit> for ParseError {
    fn from(limit: ParseLimit) -> ParseError {
        ParseError::Limit(limit)
    }
}

/// Each token and tree node is one step: a parse past this many per character is not advancing.
const STEPS_PER_CHAR: u64 = 64;
const BASE_STEPS: u64 = 4096;
const PARSE_MS: u64 = 2000;
const PARSE_DEPTH: u64 = 64;
/// How deep one text's compound commands may nest when handed to brush-parser, which recurses once per level (some
/// 20 KiB of stack each in a debug build, 8 KiB in a release one).
const BRUSH_DEPTH: u64 = 24;
/// How deep `case`s, and parentheses (`((`'s included), may nest in one text: brush-parser re-reads them when it
/// backtracks, about twice the work per level.
const BACKTRACK_DEPTH: usize = 8;
/// The stack of the thread a top-level parse runs on: reserved, and touched only as deep as the parse goes.
const BRUSH_STACK: usize = 64 << 20;
/// The longest text a top-level parse reads, in bytes.
const TEXT_BYTES: usize = 1 << 20;
/// brush-parser's own bound on expansions nested in one another (its `MAX_EXPANSION_NESTING`).
const BRUSH_EXPANSIONS: u64 = 32;
/// How many steps pass between two reads of the clock.
const CLOCK_EVERY: u64 = 256;

/// The running top-level parse's budget, shared by the parses nested in it.
struct Budget {
    steps_bound: u64,
    ms_bound: u64,
    depth_bound: u64,
    /// `None` when the bound is too far to name an instant: never reached.
    deadline: Option<Instant>,
    steps: u64,
    depth: u64,
}

thread_local! {
    /// `None` between parses.
    static BUDGET: RefCell<Option<Budget>> = const { RefCell::new(None) };
}

/// The top-level parse's budget, removed on every way out of it.
struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        BUDGET.with_borrow_mut(|budget| *budget = None);
    }
}

/// One nesting level of the running budget, given back on every way out of it.
struct Nested;

impl Drop for Nested {
    fn drop(&mut self) {
        BUDGET.with_borrow_mut(|budget| {
            if let Some(budget) = budget {
                budget.depth = budget.depth.saturating_sub(1);
            }
        });
    }
}

/// Parse `text`, within `limits` (defaults: steps by its length, 2 s, 64 levels, 1 MiB); past one, or text that does
/// not parse, `Err`. Only the reader's own nested parses run on a thread that has a budget ([`parse_nested`]); this
/// entry is always top-level. A top-level parse runs on a thread of its own with `BRUSH_STACK` of stack, waited for until
/// its deadline at most: past it the parse is refused and its thread left to finish alone, since brush-parser's own
/// calls cannot be stopped midway. A parse whose thread panics is refused too.
pub fn parse(text: &str, limits: ParseLimits) -> Result<Script, ParseError> {
    if text.len() > TEXT_BYTES {
        return Err(ParseError::Limit(ParseLimit {
            limit: LimitKind::Length,
            bound: u64::try_from(TEXT_BYTES).unwrap_or(u64::MAX),
        }));
    }
    let units = u64::try_from(text.encode_utf16().count()).unwrap_or(u64::MAX);
    let ms_bound = limits.ms.unwrap_or(PARSE_MS);
    let deadline = Instant::now().checked_add(Duration::from_millis(ms_bound));
    let budget = Budget {
        steps_bound: limits.steps.unwrap_or_else(|| {
            STEPS_PER_CHAR
                .saturating_mul(units)
                .saturating_add(BASE_STEPS)
        }),
        ms_bound,
        depth_bound: limits.depth.unwrap_or(PARSE_DEPTH),
        deadline,
        steps: 0,
        depth: 0,
    };
    let text = text.to_owned();
    let (sent, answer) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("guard-parse".to_owned())
        .stack_size(BRUSH_STACK)
        .spawn(move || {
            BUDGET.with_borrow_mut(|slot| *slot = Some(budget));
            let _installed = Installed;
            // No one listens once the deadline passed.
            let _ = sent.send(read(&text));
        })
        .map_err(|error| ParseError::Thread(error.to_string()))?;
    let answered = match deadline {
        Some(deadline) => answer.recv_timeout(deadline.saturating_duration_since(Instant::now())),
        None => answer.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    match answered {
        Ok(read) => read,
        Err(RecvTimeoutError::Timeout) => Err(ParseError::Limit(ParseLimit {
            limit: LimitKind::Ms,
            bound: ms_bound,
        })),
        Err(RecvTimeoutError::Disconnected) => Err(ParseError::Thread("it panicked".to_owned())),
    }
}

/// A substitution's or expansion's text, read inside the parse running on this thread: one level deeper, sharing its
/// budget (steps, clock and depth), never a limit of its own.
fn parse_nested(text: &str) -> Result<Script, ParseError> {
    let _nested = deeper()?;
    read(text)
}

/// What a read outside a parse meets: no budget is installed on this thread, so no step is allowed. Only [`parse`]
/// installs one; a reader called any other way is refused rather than left unbounded.
fn unbudgeted() -> ParseLimit {
    ParseLimit {
        limit: LimitKind::Steps,
        bound: 0,
    }
}

/// One step, counted against the running parse's budget.
fn tick() -> Result<(), ParseLimit> {
    BUDGET.with_borrow_mut(|budget| {
        let Some(budget) = budget else {
            return Err(unbudgeted());
        };
        budget.steps += 1;
        if budget.steps > budget.steps_bound {
            return Err(ParseLimit {
                limit: LimitKind::Steps,
                bound: budget.steps_bound,
            });
        }
        if budget.steps % CLOCK_EVERY == 0 {
            return clock_of(budget);
        }
        Ok(())
    })
}

fn clock_of(budget: &Budget) -> Result<(), ParseLimit> {
    if budget.deadline.is_some_and(|d| Instant::now() > d) {
        return Err(ParseLimit {
            limit: LimitKind::Ms,
            bound: budget.ms_bound,
        });
    }
    Ok(())
}

/// The running parse's clock, read once a call into brush-parser returns.
fn clock() -> Result<(), ParseLimit> {
    BUDGET.with_borrow(|budget| budget.as_ref().map_or(Err(unbudgeted()), clock_of))
}

/// One level deeper, given back when the returned guard drops.
fn deeper() -> Result<Nested, ParseLimit> {
    let over = BUDGET.with_borrow_mut(|budget| {
        let Some(budget) = budget else {
            return Err(unbudgeted());
        };
        budget.depth += 1;
        Ok((budget.depth > budget.depth_bound).then_some(budget.depth_bound))
    });
    let nested = Nested;
    match over? {
        Some(bound) => Err(ParseLimit {
            limit: LimitKind::Depth,
            bound,
        }),
        None => Ok(nested),
    }
}

/// Whether `levels` more levels fit, before brush-parser recurses into them: within `BRUSH_DEPTH`, and within what
/// the running budget has left.
fn room(levels: u64) -> Result<(), ParseLimit> {
    if levels > BRUSH_DEPTH {
        return Err(ParseLimit {
            limit: LimitKind::Depth,
            bound: BRUSH_DEPTH,
        });
    }
    BUDGET.with_borrow(|budget| match budget {
        None => Err(unbudgeted()),
        Some(budget) if budget.depth.saturating_add(levels) > budget.depth_bound => {
            Err(ParseLimit {
                limit: LimitKind::Depth,
                bound: budget.depth_bound,
            })
        }
        Some(_) => Ok(()),
    })
}

/// bash's syntax as `bash -c` reads a command line, the way the agent runs it: `extglob` off, so `!(cmd)` is a
/// negated subshell, never a pattern; `~` is kept as text, as the rules expand it.
fn options() -> ParserOptions {
    ParserOptions {
        enable_extended_globbing: false,
        posix_mode: false,
        sh_mode: false,
        tilde_expansion_at_word_start: false,
        tilde_expansion_after_colon: false,
        parser_impl: ParserImpl::Peg,
    }
}

fn syntax(error: impl fmt::Display) -> ParseError {
    ParseError::Syntax(error.to_string())
}

/// The text whose parse panics, so a test sees what a panic in brush-parser comes to.
#[cfg(test)]
const PANICS: &str = "\u{0}panic";

/// `text` read by brush-parser, within the running budget, as a `Script`.
fn read(text: &str) -> Result<Script, ParseError> {
    read_program(&program(text)?)
}

/// `text` parsed by brush-parser, within the running budget: its own syntax alone, the substitutions in it unread.
fn program(text: &str) -> Result<ast::Program, ParseError> {
    #[cfg(test)]
    assert!(text != PANICS, "a parser bug, for the test");
    let options = options();
    let tokens = brush_parser::uncached_tokenize_str(text, &options.tokenizer_options()).map_err(
        |error| match error {
            TokenizerError::ExpansionNestingTooDeep => ParseError::Limit(ParseLimit {
                limit: LimitKind::Depth,
                bound: BRUSH_EXPANSIONS,
            }),
            other => syntax(other),
        },
    )?;
    clock()?;
    room(nesting(&tokens)?)?;
    let program = brush_parser::parse_tokens(&tokens, &options).map_err(syntax)?;
    clock()?;
    Ok(program)
}

/// What `program` runs, the substitutions in it read, as a `Script`.
fn read_program(program: &ast::Program) -> Result<Script, ParseError> {
    let options = options();
    let mut reader = Reader {
        options: &options,
        commands: Vec::new(),
        functions: Vec::new(),
        in_function: None,
    };
    for list in &program.complete_commands {
        reader.list(list)?;
    }
    Ok(reader.finish())
}

/// What a token opens, to be closed by a later one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opener {
    Paren,
    Brace,
    If,
    Loop,
    Case,
    Test,
    /// A `!` inside `[[ … ]]`, closed with it.
    Not,
    /// `coproc`, whose command nests in it; never closed.
    Coproc,
}

/// At least how deep brush-parser will recurse into the tokens: the most compound commands, parentheses, `coproc`s
/// and `[[ ! … ]]` operators open at once. An opener counts wherever it stands, as a word too (`echo if`): an excess
/// only refuses sooner. A reserved closer counts where a command starts, never after a redirection operator or a `|`
/// (which also separates case patterns), and only when it closes the innermost opener, so a closer bash reads as a
/// word (`echo >fi`, `a=(fi)`, `b|esac)`) never hides an opener that stays open. `case`s and parentheses nested past
/// `BACKTRACK_DEPTH` are refused here.
fn nesting(tokens: &[Token]) -> Result<u64, ParseLimit> {
    let mut open: Vec<Opener> = Vec::new();
    let mut deepest = 0;
    let mut head = true;
    for token in tokens {
        tick()?;
        if u64::try_from(deepest).unwrap_or(u64::MAX) > BRUSH_DEPTH {
            break;
        }
        let closes = match token {
            Token::Operator(op, _) => {
                if op == "(" {
                    open.push(Opener::Paren);
                }
                head = !op.contains(['<', '>', '|']) || op == "||";
                (op == ")").then_some(Opener::Paren)
            }
            Token::Word(w, _) => {
                let w = w.as_str();
                if let Some(opener) = word_opens(w, open.contains(&Opener::Test)) {
                    open.push(opener);
                }
                let closes = word_closes(w, head);
                head = word_starts_command(w);
                closes
            }
        };
        deepest = deepest.max(open.len());
        if matches!(open.last(), Some(Opener::Case | Opener::Paren)) {
            let kind = open.last().copied();
            if open.iter().filter(|o| Some(**o) == kind).count() > BACKTRACK_DEPTH {
                return Err(ParseLimit {
                    limit: LimitKind::Depth,
                    bound: u64::try_from(BACKTRACK_DEPTH).unwrap_or(u64::MAX),
                });
            }
        }
        if let Some(kind) = closes {
            // A `!` inside `[[ … ]]` ends with the group or the test that holds it.
            if matches!(kind, Opener::Paren | Opener::Test) {
                let nots = open.iter().rev().take_while(|o| **o == Opener::Not).count();
                open.truncate(open.len() - nots);
            }
            if open.last() == Some(&kind) {
                open.pop();
            }
        }
    }
    Ok(u64::try_from(deepest).unwrap_or(u64::MAX))
}

/// What the word `w` opens, if anything: `!` opens only inside `[[ … ]]` (`in_test`).
fn word_opens(w: &str, in_test: bool) -> Option<Opener> {
    match w {
        "if" => Some(Opener::If),
        "while" | "until" | "for" | "select" => Some(Opener::Loop),
        "case" => Some(Opener::Case),
        "{" => Some(Opener::Brace),
        "[[" => Some(Opener::Test),
        "coproc" => Some(Opener::Coproc),
        "!" if in_test => Some(Opener::Not),
        _ => None,
    }
}

/// What the word `w` closes, if anything: a keyword closer only at a command's head (`head`), `]]` anywhere.
fn word_closes(w: &str, head: bool) -> Option<Opener> {
    match w {
        "fi" if head => Some(Opener::If),
        "done" if head => Some(Opener::Loop),
        "esac" if head => Some(Opener::Case),
        "}" if head => Some(Opener::Brace),
        "]]" => Some(Opener::Test),
        _ => None,
    }
}

/// Whether the word after `w` is at a command's head: `w` is a keyword a command follows.
fn word_starts_command(w: &str) -> bool {
    matches!(
        w,
        "if" | "then"
            | "else"
            | "elif"
            | "do"
            | "while"
            | "until"
            | "{"
            | "}"
            | "!"
            | "time"
            | "fi"
            | "done"
            | "esac"
    )
}

/// The literal text of a word whose segments are all literal, else `None`.
pub fn literal(word: &[Segment]) -> Option<String> {
    let mut out = String::new();
    for segment in word {
        match segment {
            Segment::Lit { text, .. } => out.push_str(text),
            _ => return None,
        }
    }
    Some(out)
}

/// `^(?:\d+-?|-)$`: a word `>&` reads as a file descriptor rather than a file: `2`, `2-`, `-`.
fn fd_dup(text: &str) -> bool {
    let digits = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if digits.len() == text.len() {
        return text == "-";
    }
    digits.is_empty() || digits == "-"
}

/// Whether a `>&` target names a file: a word that is not a literal fd (`2`, `2-`, `-`) is taken to be one.
fn is_file_target(word: &[Segment]) -> bool {
    literal(word).is_none_or(|text| !fd_dup(&text))
}

/// The characters that make a word a pattern the shell expands to file names or alternatives.
const GLOB_CHARS: [char; 5] = ['*', '?', '[', '{', '~'];

fn lit(text: &str) -> Word {
    vec![Segment::Lit {
        text: text.to_owned(),
        quoted: false,
    }]
}

/// A command being read.
#[derive(Default)]
struct Built {
    words: Vec<Word>,
    stdin: Option<String>,
    herestring: Option<Word>,
    /// The position in `Reader::commands` of the command whose output this one reads.
    piped_from: Option<usize>,
    in_function: Option<String>,
    writes: Vec<Word>,
    reads: Vec<Word>,
    /// Read out of another command's text so what bash runs in it is checked (an array's elements, a heredoc's
    /// substitutions): no pipeline stage of its own.
    aside: bool,
}

impl Built {
    fn is_empty(&self) -> bool {
        self.words.is_empty()
            && self.stdin.is_none()
            && self.herestring.is_none()
            && self.writes.is_empty()
            && self.reads.is_empty()
    }
}

/// brush-parser's tree, read into commands.
struct Reader<'o> {
    options: &'o ParserOptions,
    commands: Vec<Built>,
    /// Each function's body as a range of `commands`.
    functions: Vec<(String, Range<usize>)>,
    /// The function whose body is being read.
    in_function: Option<String>,
}

impl Reader<'_> {
    /// The commands read, each `piped_from` the shared command it names.
    fn finish(self) -> Script {
        let mut done: Vec<Arc<Command>> = Vec::with_capacity(self.commands.len());
        for b in self.commands {
            let piped_from = b.piped_from.and_then(|at| done.get(at).cloned());
            done.push(Arc::new(Command {
                words: b.words,
                stdin: b.stdin,
                herestring: b.herestring,
                piped_from,
                in_function: b.in_function,
                writes: b.writes,
                reads: b.reads,
            }));
        }
        let commands_of = |range: Range<usize>| -> Vec<Command> {
            done.get(range)
                .unwrap_or_default()
                .iter()
                .map(|c| Command::clone(c))
                .collect()
        };
        let functions = self
            .functions
            .into_iter()
            .map(|(name, body)| (name, commands_of(body)))
            .collect();
        Script {
            commands: commands_of(0..done.len()),
            functions,
        }
    }

    fn built(&self) -> Built {
        Built {
            in_function: self.in_function.clone(),
            ..Built::default()
        }
    }

    /// Keep a command that holds anything.
    fn emit(&mut self, b: Built) {
        if !b.is_empty() {
            self.commands.push(b);
        }
    }

    fn list(&mut self, list: &CompoundList) -> Result<(), ParseError> {
        for item in &list.0 {
            tick()?;
            self.pipeline(&item.0.first)?;
            for next in &item.0.additional {
                let (ast::AndOr::And(p) | ast::AndOr::Or(p)) = next;
                self.pipeline(p)?;
            }
        }
        Ok(())
    }

    /// Each stage's first command reads the output of the stage before's last one; commands read aside are neither.
    fn pipeline(&mut self, pipeline: &Pipeline) -> Result<(), ParseError> {
        let mut upstream = None;
        for cmd in &pipeline.seq {
            let start = self.commands.len();
            self.command(cmd)?;
            let stage = start..self.commands.len();
            let first = stage
                .clone()
                .find(|&at| self.commands.get(at).is_some_and(|c| !c.aside));
            if let Some(first) = first.and_then(|at| self.commands.get_mut(at))
                && first.piped_from.is_none()
            {
                first.piped_from = upstream;
            }
            upstream = stage
                .rev()
                .find(|&at| self.commands.get(at).is_some_and(|c| !c.aside));
        }
        Ok(())
    }

    fn command(&mut self, cmd: &ast::Command) -> Result<(), ParseError> {
        tick()?;
        match cmd {
            ast::Command::Simple(simple) => {
                let mut b = self.built();
                let items = simple.prefix.iter().flat_map(|p| &p.0);
                let name = simple.word_or_name.iter();
                let suffix = simple.suffix.iter().flat_map(|s| &s.0);
                for item in items {
                    self.item(item, &mut b)?;
                }
                for word in name {
                    b.words.push(self.word(word)?);
                }
                for item in suffix {
                    self.item(item, &mut b)?;
                }
                self.emit(b);
            }
            ast::Command::Compound(compound, redirects) => {
                self.compound(compound, redirects.as_ref())?;
            }
            ast::Command::Function(function) => {
                let name = function.fname.value.clone();
                let outer = self.in_function.replace(name.clone());
                let start = self.commands.len();
                let read = self.compound(&function.body.0, function.body.1.as_ref());
                self.in_function = outer;
                read?;
                self.set_function(name, start..self.commands.len());
            }
        }
        Ok(())
    }

    /// A redefinition keeps its place.
    fn set_function(&mut self, name: String, body: Range<usize>) {
        match self.functions.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = body,
            None => self.functions.push((name, body)),
        }
    }

    /// A word of a simple command. An array assignment's elements are also a command of their own, before it:
    /// `"${a[@]}"` runs them, and the rules track no arrays. So is a declaration builtin's quoted one
    /// (`declare -a a='(…)'`), which bash reads as an array too.
    fn item(&mut self, item: &CommandPrefixOrSuffixItem, b: &mut Built) -> Result<(), ParseError> {
        match item {
            CommandPrefixOrSuffixItem::IoRedirect(redirect) => self.redirect(redirect, b),
            CommandPrefixOrSuffixItem::AssignmentWord(assignment, word) => {
                if let ast::AssignmentValue::Array(elements) = &assignment.value {
                    let mut array = Built {
                        aside: true,
                        ..self.built()
                    };
                    for (_, value) in elements {
                        array.words.push(self.word(value)?);
                    }
                    self.emit(array);
                    b.words.push(self.word(word)?);
                    return Ok(());
                }
                let word = self.word(word)?;
                self.declared_array(b, &word)?;
                b.words.push(word);
                Ok(())
            }
            CommandPrefixOrSuffixItem::Word(word) => {
                let word = self.word(word)?;
                self.declared_array(b, &word)?;
                b.words.push(word);
                Ok(())
            }
            CommandPrefixOrSuffixItem::ProcessSubstitution(_, subshell) => {
                b.words.push(vec![self.process(subshell)?]);
                Ok(())
            }
        }
    }

    /// `name=(…)` given whole, quoted, to a declaration builtin (`b`'s head so far): its elements as commands. Text
    /// that does not parse as words is no array bash could run either.
    fn declared_array(&mut self, b: &Built, word: &[Segment]) -> Result<(), ParseError> {
        let head = b.words.first().and_then(|w| literal(w));
        if !matches!(
            head.as_deref(),
            Some("declare" | "local" | "typeset" | "readonly")
        ) {
            return Ok(());
        }
        let Some(text) = literal(word) else {
            return Ok(());
        };
        let Some((name, value)) = text.split_once('=') else {
            return Ok(());
        };
        let name = name.strip_suffix('+').unwrap_or(name);
        let Some(inner) = value.strip_prefix('(').and_then(|v| v.strip_suffix(')')) else {
            return Ok(());
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Ok(());
        }
        let script = match parse_nested(inner) {
            Ok(script) => script,
            Err(ParseError::Syntax(_)) => return Ok(()),
            Err(other) => return Err(other),
        };
        for cmd in script.commands {
            let mut array = Built {
                aside: true,
                ..self.built()
            };
            array.words.clone_from(&cmd.words);
            self.emit(array);
        }
        Ok(())
    }

    /// A compound command: its header as a command where it holds words, its body's commands, then its
    /// redirections; a `while`/`until` loop's stdin (`done < …`, `done <<< …`) is what its condition command reads.
    fn compound(
        &mut self,
        compound: &CompoundCommand,
        redirects: Option<&ast::RedirectList>,
    ) -> Result<(), ParseError> {
        let _level = deeper()?;
        let mut head = None;
        match compound {
            CompoundCommand::BraceGroup(group) => self.list(&group.list)?,
            CompoundCommand::Subshell(subshell) => self.list(&subshell.list)?,
            CompoundCommand::ForClause(clause) => self.for_clause(clause)?,
            CompoundCommand::ArithmeticForClause(clause) => {
                let texts: Vec<&str> = [&clause.initializer, &clause.condition, &clause.updater]
                    .into_iter()
                    .flatten()
                    .map(|expr| expr.value.as_str())
                    .collect();
                let mut b = self.built();
                b.words.push(lit("for"));
                b.words.push(self.embedded_word(&texts, false)?);
                self.emit(b);
                self.list(&clause.body.list)?;
            }
            CompoundCommand::CaseClause(clause) => self.case_clause(clause)?,
            CompoundCommand::IfClause(clause) => self.if_clause(clause)?,
            CompoundCommand::WhileClause(clause) | CompoundCommand::UntilClause(clause) => {
                let start = self.commands.len();
                self.list(&clause.0)?;
                head = (self.commands.len() > start).then_some(start);
                self.list(&clause.1.list)?;
            }
            CompoundCommand::Coprocess(coprocess) => self.command(&coprocess.body)?,
            CompoundCommand::ExtendedTest(test) => {
                let mut b = self.built();
                b.words = self.test_words(&test.expr)?;
                self.emit(b);
            }
            CompoundCommand::Arithmetic(arithmetic) => {
                let mut b = self.built();
                b.words.push(lit("(("));
                b.words
                    .push(self.embedded_word(&[arithmetic.expr.value.as_str()], false)?);
                self.emit(b);
            }
        }
        let Some(redirects) = redirects else {
            return Ok(());
        };
        let mut b = self.built();
        for redirect in &redirects.0 {
            self.redirect(redirect, &mut b)?;
        }
        if let Some(head) = head.and_then(|at| self.commands.get_mut(at)) {
            head.reads.append(&mut b.reads);
            if head.herestring.is_none() {
                head.herestring = b.herestring.take();
            }
        }
        self.emit(b);
        Ok(())
    }

    /// `for NAME in WORDS; do BODY; done`: the header as a command, then the body, read once for each plain word the
    /// list holds.
    fn for_clause(&mut self, clause: &ast::ForClauseCommand) -> Result<(), ParseError> {
        let mut b = self.built();
        b.words.push(lit("for"));
        b.words.push(lit(&clause.variable_name));
        let mut listed = Vec::new();
        if let Some(values) = &clause.values {
            b.words.push(lit("in"));
            for value in values {
                let word = self.word(value)?;
                listed.push(literal(&word).filter(|text| !text.contains(GLOB_CHARS)));
                b.words.push(word);
            }
        }
        self.emit(b);
        // A list of plain words runs the body once for each: it is read that many times, the variable
        // set to each word before its turn, so no word hides in a loop the body reads once.
        let turns: Option<Vec<String>> = listed.into_iter().collect();
        match turns {
            Some(turns) if turns.len() > 1 => {
                for turn in turns {
                    let mut set = self.built();
                    set.words
                        .push(lit(&format!("{}={turn}", clause.variable_name)));
                    self.emit(set);
                    self.list(&clause.body.list)?;
                }
            }
            _ => self.list(&clause.body.list)?,
        }
        Ok(())
    }

    /// `case WORD in PATTERNS) BODY;; … esac`: the header as a command, then every body.
    fn case_clause(&mut self, clause: &ast::CaseClauseCommand) -> Result<(), ParseError> {
        let mut b = self.built();
        b.words.push(lit("case"));
        b.words.push(self.word(&clause.value)?);
        b.words.push(lit("in"));
        for pattern in clause.cases.iter().flat_map(|case| &case.patterns) {
            b.words.push(self.word(pattern)?);
        }
        self.emit(b);
        for case in &clause.cases {
            if let Some(body) = &case.cmd {
                self.list(body)?;
            }
        }
        Ok(())
    }

    /// `if CONDITION; then BODY; elif …; else …; fi`: each condition and body in turn.
    fn if_clause(&mut self, clause: &ast::IfClauseCommand) -> Result<(), ParseError> {
        self.list(&clause.condition)?;
        self.list(&clause.then)?;
        for other in clause.elses.iter().flatten() {
            if let Some(condition) = &other.condition {
                self.list(condition)?;
            }
            self.list(&other.body)?;
        }
        Ok(())
    }

    /// `[[ … ]]` as the words it holds, its operators included, in order; read without recursion, as a long
    /// `&&` chain nests one level per operand.
    fn test_words(&mut self, expr: &ExtendedTestExpr) -> Result<Vec<Word>, ParseError> {
        enum Item<'a> {
            Expr(&'a ExtendedTestExpr),
            Text(String),
        }
        let mut words = vec![lit("[[")];
        let mut todo = vec![Item::Text("]]".to_owned()), Item::Expr(expr)];
        while let Some(item) = todo.pop() {
            tick()?;
            let expr = match item {
                Item::Text(text) => {
                    words.push(lit(&text));
                    continue;
                }
                Item::Expr(expr) => expr,
            };
            match expr {
                ExtendedTestExpr::And(left, right) | ExtendedTestExpr::Or(left, right) => {
                    let op = if matches!(expr, ExtendedTestExpr::And(..)) {
                        "&&"
                    } else {
                        "||"
                    };
                    todo.push(Item::Expr(right));
                    todo.push(Item::Text(op.to_owned()));
                    todo.push(Item::Expr(left));
                }
                ExtendedTestExpr::Not(inner) => {
                    todo.push(Item::Expr(inner));
                    todo.push(Item::Text("!".to_owned()));
                }
                ExtendedTestExpr::Parenthesized(inner) => {
                    todo.push(Item::Text(")".to_owned()));
                    todo.push(Item::Expr(inner));
                    todo.push(Item::Text("(".to_owned()));
                }
                ExtendedTestExpr::UnaryTest(predicate, operand) => {
                    words.push(lit(&predicate.to_string()));
                    words.push(self.word(operand)?);
                }
                ExtendedTestExpr::BinaryTest(predicate, left, right) => {
                    words.push(self.word(left)?);
                    words.push(lit(&predicate.to_string()));
                    words.push(self.word(right)?);
                }
            }
        }
        Ok(words)
    }

    /// A redirection: the file it writes or reads, its heredoc or here-string; a descriptor duplication is neither.
    fn redirect(&mut self, redirect: &IoRedirect, b: &mut Built) -> Result<(), ParseError> {
        tick()?;
        match redirect {
            IoRedirect::File(_, kind, target) => {
                let word = match target {
                    IoFileRedirectTarget::Filename(word)
                    | IoFileRedirectTarget::Duplicate(word) => self.word(word)?,
                    IoFileRedirectTarget::ProcessSubstitution(_, subshell) => {
                        vec![self.process(subshell)?]
                    }
                    IoFileRedirectTarget::Fd(_) => return Ok(()),
                };
                match kind {
                    IoFileRedirectKind::Read => b.reads.push(word),
                    IoFileRedirectKind::Write
                    | IoFileRedirectKind::Append
                    | IoFileRedirectKind::ReadAndWrite
                    | IoFileRedirectKind::Clobber => b.writes.push(word),
                    IoFileRedirectKind::DuplicateOutput if is_file_target(&word) => {
                        b.writes.push(word);
                    }
                    IoFileRedirectKind::DuplicateOutput | IoFileRedirectKind::DuplicateInput => {}
                }
            }
            IoRedirect::HereDocument(_, heredoc) => {
                let body = &heredoc.doc.value;
                b.stdin = Some(body.strip_suffix('\n').unwrap_or(body).to_owned());
                // Unquoted, its body is expanded before the command runs: what that runs is a `:` command's.
                if heredoc.requires_expansion {
                    let pieces = word::parse_heredoc(body, self.options).map_err(syntax)?;
                    let mut expanded = Vec::new();
                    self.pieces(&pieces, true, &mut expanded)?;
                    expanded.retain(|segment| !matches!(segment, Segment::Lit { .. }));
                    if !expanded.is_empty() {
                        let mut aside = Built {
                            aside: true,
                            ..self.built()
                        };
                        aside.words = vec![lit(":"), expanded];
                        self.emit(aside);
                    }
                }
            }
            IoRedirect::HereString(_, word) => b.herestring = Some(self.word(word)?),
            IoRedirect::OutputAndError(word, _) => {
                let word = self.word(word)?;
                b.writes.push(word);
            }
        }
        Ok(())
    }

    /// A process substitution's commands, read as a substitution nested in this text.
    fn process(&mut self, subshell: &SubshellCommand) -> Result<Segment, ParseError> {
        let _level = deeper()?;
        let mut nested = Reader {
            options: self.options,
            commands: Vec::new(),
            functions: Vec::new(),
            in_function: None,
        };
        nested.list(&subshell.list)?;
        Ok(Segment::Sub {
            script: Box::new(nested.finish()),
            quoted: false,
            proc_: true,
        })
    }

    /// One word, quotes removed, parameters and substitutions kept as segments.
    fn word(&mut self, word: &ast::Word) -> Result<Word, ParseError> {
        let pieces = word::parse(&word.value, self.options).map_err(syntax)?;
        let mut out = Vec::new();
        self.pieces(&pieces, false, &mut out)?;
        Ok(out)
    }

    /// `pieces` as segments onto `out`: adjacent text is one literal; inside double quotes, `quoted`.
    fn pieces(
        &mut self,
        pieces: &[WordPieceWithSource],
        quoted: bool,
        out: &mut Word,
    ) -> Result<(), ParseError> {
        fn flush(out: &mut Word, text: &mut String, quoted: bool) {
            if !text.is_empty() {
                out.push(Segment::Lit {
                    text: std::mem::take(text),
                    quoted,
                });
            }
        }
        let mut text = String::new();
        for piece in pieces {
            tick()?;
            let segment = match &piece.piece {
                // Inside double quotes, a backslash before a newline joins the lines.
                WordPiece::Text(t) if quoted && t.contains("\\\n") => {
                    text.push_str(&t.replace("\\\n", ""));
                    continue;
                }
                WordPiece::Text(t) => {
                    text.push_str(t);
                    continue;
                }
                WordPiece::EscapeSequence(escaped) => {
                    push_escaped(&mut text, escaped);
                    continue;
                }
                WordPiece::TildeExpansion(tilde) => {
                    push_tilde(&mut text, tilde);
                    continue;
                }
                WordPiece::SingleQuotedText(t) => Segment::Lit {
                    text: t.clone(),
                    quoted: true,
                },
                WordPiece::AnsiCQuotedText(raw) => Segment::Lit {
                    text: ansi_c(raw),
                    quoted: true,
                },
                WordPiece::DoubleQuotedSequence(inner)
                | WordPiece::GettextDoubleQuotedSequence(inner) => {
                    flush(out, &mut text, quoted);
                    let at = out.len();
                    self.pieces(inner, true, out)?;
                    if out.len() == at {
                        out.push(Segment::Lit {
                            text: String::new(),
                            quoted: true,
                        });
                    }
                    continue;
                }
                WordPiece::ParameterExpansion(expr) => self.param(expr, quoted)?,
                WordPiece::CommandSubstitution(body)
                | WordPiece::BackquotedCommandSubstitution(body) => Segment::Sub {
                    script: Box::new(parse_nested(body)?),
                    quoted,
                    proc_: false,
                },
                WordPiece::ArithmeticExpression(expr) => self.arithmetic(&expr.value, quoted)?,
            };
            flush(out, &mut text, quoted);
            out.push(segment);
        }
        flush(out, &mut text, quoted);
        Ok(())
    }

    /// `$(( … ))`: its value is read as 0, unless a substitution in it makes it unknown.
    fn arithmetic(&mut self, text: &str, quoted: bool) -> Result<Segment, ParseError> {
        let arg = self.embedded(&[text], quoted)?;
        if !holds_sub(&arg) {
            return Ok(Segment::Lit {
                text: "0".to_owned(),
                quoted,
            });
        }
        Ok(Segment::Param {
            name: "((".to_owned(),
            quoted,
            op: Some(ParamOp::Other),
            arg: Some(Box::new(arg)),
        })
    }

    /// A parameter expansion as a segment: the operators the rules evaluate with their word parsed, any other form
    /// `Other` with the parameters and substitutions bash expands in it.
    fn param(&mut self, expr: &ParameterExpr, quoted: bool) -> Result<Segment, ParseError> {
        match param_form(expr) {
            ParamForm::Evaluated {
                parameter,
                indirect,
                operator,
            } => self.evaluated(parameter, indirect, operator, quoted),
            ParamForm::Other { parameter, texts } => self.other(parameter, &texts, quoted),
            ParamForm::Length(parameter) => Ok(Segment::Param {
                name: name_of(parameter),
                quoted,
                op: Some(ParamOp::Other),
                arg: None,
            }),
            ParamForm::Names(name) => Ok(Segment::Param {
                name: name.to_owned(),
                quoted,
                op: Some(ParamOp::Other),
                arg: Some(Box::new(self.embedded(&[], quoted)?)),
            }),
        }
    }

    /// A plain parameter or one with a test operator (`${a:-w}`, `${a=w}`…): its word parsed as the operator's
    /// argument. Indirect (`${!a}`) and indexed (`${a[i]}`) forms are `Other`, the word kept as text bash expands.
    fn evaluated(
        &mut self,
        parameter: &Parameter,
        indirect: bool,
        operator: Option<(ParamOp, Option<&str>)>,
        quoted: bool,
    ) -> Result<Segment, ParseError> {
        let indexed = matches!(
            parameter,
            Parameter::NamedWithIndex { .. } | Parameter::NamedWithAllIndices { .. }
        );
        if indirect || indexed {
            let texts: Vec<&str> = operator.and_then(|(_, value)| value).into_iter().collect();
            return self.other(parameter, &texts, quoted);
        }
        let (op, arg) = match operator {
            None => (None, None),
            Some((op, value)) => (
                Some(op),
                Some(Box::new(
                    self.default_script(value.unwrap_or_default(), quoted)?,
                )),
            ),
        };
        Ok(Segment::Param {
            name: name_of(parameter),
            quoted,
            op,
            arg,
        })
    }

    /// The word of `${X:-word}` and its kin, read as a command line so its words are fields; text that is no command
    /// line (`<no output>`, a lone `<`) is one word, as bash reads it there. Such a word stays refused when it holds
    /// what one-word reading can miss: unquoted, a process substitution bash runs there; anywhere, a `$'…'`, which bash
    /// reads as an ANSI-C quote or as text (and runs the `$(…)` in it) by context and version. Both are looked for once
    /// line continuations are joined, as bash joins them.
    fn default_script(&mut self, text: &str, quoted: bool) -> Result<Script, ParseError> {
        let one_word = || {
            let joined = text.replace("\\\n", "");
            !joined.contains("$'") && (quoted || !(joined.contains("<(") || joined.contains(">(")))
        };
        let _nested = deeper()?;
        // Only the default's own syntax is retried as one word: an error from a substitution inside it would recur.
        match program(text) {
            Ok(program) => read_program(&program),
            Err(ParseError::Syntax(error)) if one_word() => {
                let pieces = if quoted {
                    word::parse_double_quoted_text(
                        text,
                        DoubleQuotedTextKind::WordInDoubleQuotes,
                        self.options,
                    )
                } else {
                    word::parse(text, self.options)
                }
                .map_err(syntax)?;
                if opens_unread_expansion(&pieces) {
                    return Err(ParseError::Syntax(error));
                }
                let mut words = Vec::new();
                self.pieces(&pieces, quoted, &mut words)?;
                Ok(one_word_script(words))
            }
            Err(error) => Err(error),
        }
    }

    /// A parameter form this checker does not evaluate: what bash expands in its index and in `texts` is kept.
    fn other(
        &mut self,
        parameter: &Parameter,
        texts: &[&str],
        quoted: bool,
    ) -> Result<Segment, ParseError> {
        let index = match parameter {
            Parameter::NamedWithIndex { index, .. } => Some(index.as_str()),
            _ => None,
        };
        let texts: Vec<&str> = index.into_iter().chain(texts.iter().copied()).collect();
        Ok(Segment::Param {
            name: name_of(parameter),
            quoted,
            op: Some(ParamOp::Other),
            arg: Some(Box::new(self.embedded(&texts, quoted)?)),
        })
    }

    /// The parameters and substitutions bash expands in `texts`, words that are no command line (an arithmetic
    /// body, a pattern, a replacement, an index), as one command's one word; the text around them is dropped.
    fn embedded(&mut self, texts: &[&str], quoted: bool) -> Result<Script, ParseError> {
        Ok(one_word_script(self.embedded_word(texts, quoted)?))
    }

    fn embedded_word(&mut self, texts: &[&str], quoted: bool) -> Result<Word, ParseError> {
        let mut all = Vec::new();
        for text in texts {
            let pieces = if quoted {
                word::parse_double_quoted_text(
                    text,
                    DoubleQuotedTextKind::WordInDoubleQuotes,
                    self.options,
                )
            } else {
                word::parse(text, self.options)
            }
            .map_err(syntax)?;
            self.pieces(&pieces, quoted, &mut all)?;
        }
        Ok(all
            .into_iter()
            .filter(|segment| !matches!(segment, Segment::Lit { .. }))
            .collect())
    }
}

/// What a parameter expansion is, as [`Parser::param`] turns it into a segment.
enum ParamForm<'e> {
    /// A plain parameter, or one with a test operator and its word (`${a:-w}`, `${a=w}`, `${a+w}`, `${a?w}`).
    Evaluated {
        parameter: &'e Parameter,
        indirect: bool,
        operator: Option<(ParamOp, Option<&'e str>)>,
    },
    /// A form the rules do not evaluate (patterns, substrings, replacements, transforms), with the texts bash
    /// expands in it.
    Other {
        parameter: &'e Parameter,
        texts: Vec<&'e str>,
    },
    /// `${#a}`.
    Length(&'e Parameter),
    /// `${!prefix*}` and `${!a[@]}`: a name, no parameter read.
    Names(&'e str),
}

/// A parameter with a test operator and its word.
fn tested<'e>(
    parameter: &'e Parameter,
    indirect: bool,
    op: ParamOp,
    value: Option<&'e str>,
) -> ParamForm<'e> {
    ParamForm::Evaluated {
        parameter,
        indirect,
        operator: Some((op, value)),
    }
}

/// `expr`'s form: the operator a test variant names (`:` tests null as well as unset), or the texts of a form the
/// rules do not evaluate.
fn param_form(expr: &ParameterExpr) -> ParamForm<'_> {
    let colon = |test: &ParameterTestType, with: ParamOp, without: ParamOp| match test {
        ParameterTestType::UnsetOrNull => with,
        ParameterTestType::Unset => without,
    };
    match expr {
        ParameterExpr::Parameter {
            parameter,
            indirect,
        } => ParamForm::Evaluated {
            parameter,
            indirect: *indirect,
            operator: None,
        },
        ParameterExpr::UseDefaultValues {
            parameter,
            indirect,
            test_type,
            default_value: value,
        } => tested(
            parameter,
            *indirect,
            colon(test_type, ParamOp::ColonDash, ParamOp::Dash),
            value.as_deref(),
        ),
        ParameterExpr::AssignDefaultValues {
            parameter,
            indirect,
            test_type,
            default_value: value,
        } => tested(
            parameter,
            *indirect,
            colon(test_type, ParamOp::ColonEq, ParamOp::Eq),
            value.as_deref(),
        ),
        ParameterExpr::UseAlternativeValue {
            parameter,
            indirect,
            test_type,
            alternative_value: value,
        } => tested(
            parameter,
            *indirect,
            colon(test_type, ParamOp::ColonPlus, ParamOp::Plus),
            value.as_deref(),
        ),
        ParameterExpr::IndicateErrorIfNullOrUnset {
            parameter,
            indirect,
            test_type,
            error_message: value,
        } => tested(
            parameter,
            *indirect,
            colon(test_type, ParamOp::ColonQuestion, ParamOp::Question),
            value.as_deref(),
        ),
        ParameterExpr::ParameterLength { parameter, .. } => ParamForm::Length(parameter),
        ParameterExpr::RemoveSmallestSuffixPattern {
            parameter, pattern, ..
        }
        | ParameterExpr::RemoveLargestSuffixPattern {
            parameter, pattern, ..
        }
        | ParameterExpr::RemoveSmallestPrefixPattern {
            parameter, pattern, ..
        }
        | ParameterExpr::RemoveLargestPrefixPattern {
            parameter, pattern, ..
        }
        | ParameterExpr::UppercaseFirstChar {
            parameter, pattern, ..
        }
        | ParameterExpr::UppercasePattern {
            parameter, pattern, ..
        }
        | ParameterExpr::LowercaseFirstChar {
            parameter, pattern, ..
        }
        | ParameterExpr::LowercasePattern {
            parameter, pattern, ..
        } => ParamForm::Other {
            parameter,
            texts: pattern.iter().map(String::as_str).collect(),
        },
        ParameterExpr::Substring {
            parameter,
            offset,
            length,
            ..
        } => ParamForm::Other {
            parameter,
            texts: std::iter::once(offset)
                .chain(length)
                .map(|expr| expr.value.as_str())
                .collect(),
        },
        ParameterExpr::Transform { parameter, .. } => ParamForm::Other {
            parameter,
            texts: Vec::new(),
        },
        ParameterExpr::ReplaceSubstring {
            parameter,
            pattern,
            replacement,
            ..
        } => ParamForm::Other {
            parameter,
            texts: std::iter::once(pattern)
                .chain(replacement)
                .map(String::as_str)
                .collect(),
        },
        ParameterExpr::VariableNames { prefix: name, .. }
        | ParameterExpr::MemberKeys {
            variable_name: name,
            ..
        } => ParamForm::Names(name),
    }
}

/// Whether `pieces` keep as text a `${` brush-parser cannot read, which bash expands or refuses (`${1foo}`, bash 5.3's
/// `${ cmd; }`), split over two text pieces (`$`, `{…`); an escaped or single-quoted `${` is no such text.
fn opens_unread_expansion(pieces: &[WordPieceWithSource]) -> bool {
    let mut dollar = false;
    for piece in pieces {
        let opens = match &piece.piece {
            WordPiece::Text(text) => {
                let opens = text.contains("${") || (dollar && text.starts_with('{'));
                dollar = text.ends_with('$');
                opens
            }
            WordPiece::DoubleQuotedSequence(inner)
            | WordPiece::GettextDoubleQuotedSequence(inner) => {
                dollar = false;
                opens_unread_expansion(inner)
            }
            _ => {
                dollar = false;
                false
            }
        };
        if opens {
            return true;
        }
    }
    false
}

/// A script of one command that is `word` alone.
fn one_word_script(word: Word) -> Script {
    Script {
        commands: vec![Command {
            words: vec![word],
            stdin: None,
            herestring: None,
            piped_from: None,
            in_function: None,
            writes: Vec::new(),
            reads: Vec::new(),
        }],
        functions: Vec::new(),
    }
}

/// A parameter's name as `$` spells it: `X`, `1`, `@`, `#`, `0`.
fn name_of(parameter: &Parameter) -> String {
    match parameter {
        Parameter::Positional(n) => n.to_string(),
        Parameter::Special(special) => special.to_string(),
        Parameter::Named(name)
        | Parameter::NamedWithIndex { name, .. }
        | Parameter::NamedWithAllIndices { name, .. } => name.clone(),
    }
}

/// Whether a script's words hold a command substitution, in a parameter's word too.
fn holds_sub(script: &Script) -> bool {
    script.commands.iter().any(|c| {
        c.words.iter().flatten().any(|seg| match seg {
            Segment::Sub { .. } => true,
            Segment::Param { arg, .. } => arg.as_deref().is_some_and(holds_sub),
            Segment::Lit { .. } => false,
        })
    })
}

/// C's `c &= 0xFF`: the low byte bash keeps of an escape's value.
fn low_byte(value: u32) -> u8 {
    let [low, ..] = value.to_le_bytes();
    low
}

/// Up to `max` digits of `radix` at `at`, read: their value and count; `None` when there is none.
fn digits(s: &[char], at: &mut usize, radix: u32, max: u32) -> Option<(u32, u32)> {
    let mut value = 0u32;
    let mut len = 0;
    while len < max
        && let Some(d) = s.get(*at).and_then(|c| c.to_digit(radix))
    {
        value = value * radix + d;
        len += 1;
        *at += 1;
    }
    (len > 0).then_some((value, len))
}

/// A backslash escape's text: the escaped character, or nothing for an escaped newline (a line join).
fn push_escaped(text: &mut String, escaped: &str) {
    let c = escaped.strip_prefix('\\').unwrap_or(escaped);
    if c != "\n" {
        text.push_str(c);
    }
}

/// A tilde expansion kept as the text it was written as, which the rules expand themselves.
fn push_tilde(text: &mut String, tilde: &TildeExpr) {
    text.push('~');
    match tilde {
        TildeExpr::Home => {}
        TildeExpr::UserHome(user) => text.push_str(user),
        TildeExpr::WorkingDir => text.push('+'),
        TildeExpr::OldWorkingDir => text.push('-'),
        TildeExpr::NthDirFromTopOfDirStack { n, plus_used } => {
            if *plus_used {
                text.push('+');
            }
            text.push_str(&n.to_string());
        }
        TildeExpr::NthDirFromBottomOfDirStack { n } => {
            text.push('-');
            text.push_str(&n.to_string());
        }
    }
}

/// The inside of `$'…'`, raw: every escape bash's `ansicstr` reads is decoded to the bytes bash makes, an unknown one
/// kept with its backslash; the word ends at a NUL, as bash's does. Bytes that are no text, or a `\u` that names no
/// character, are what this checker cannot read: the text is `OPAQUE`.
fn ansi_c(raw: &str) -> String {
    fn push(bytes: &mut Vec<u8>, c: char) {
        bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
    let s: Vec<char> = raw.chars().collect();
    let mut bytes: Vec<u8> = Vec::new();
    let mut unreadable = false;
    let mut i = 0;
    while let Some(&c) = s.get(i) {
        i += 1;
        if c != '\\' {
            push(&mut bytes, c);
            continue;
        }
        let Some(&n) = s.get(i) else {
            bytes.push(b'\\');
            break;
        };
        i += 1;
        match n {
            'a' => bytes.push(0x07),
            'b' => bytes.push(0x08),
            'e' | 'E' => bytes.push(0x1b),
            'f' => bytes.push(0x0c),
            'n' => bytes.push(b'\n'),
            'r' => bytes.push(b'\r'),
            't' => bytes.push(b'\t'),
            'v' => bytes.push(0x0b),
            '\\' | '\'' | '"' | '?' => push(&mut bytes, n),
            '0'..='7' => {
                let first = n.to_digit(8).unwrap_or_default();
                let rest = digits(&s, &mut i, 8, 2);
                let value = rest.map_or(first, |(v, len)| first * 8u32.pow(len) + v);
                bytes.push(low_byte(value));
            }
            'x' => match digits(&s, &mut i, 16, 2) {
                Some((value, _)) => bytes.push(low_byte(value)),
                None => bytes.extend_from_slice(b"\\x"),
            },
            'u' | 'U' => {
                if let Some((value, _)) = digits(&s, &mut i, 16, if n == 'u' { 4 } else { 8 }) {
                    match char::from_u32(value) {
                        Some(decoded) => push(&mut bytes, decoded),
                        None => unreadable = true,
                    }
                } else {
                    bytes.push(b'\\');
                    push(&mut bytes, n);
                }
            }
            'c' => match s.get(i) {
                Some(&x) if x.is_ascii() => {
                    i += 1;
                    if x == '\\' && s.get(i) == Some(&'\\') {
                        i += 1;
                    }
                    bytes.push(if x == '?' {
                        0x7f
                    } else {
                        low_byte(u32::from(x.to_ascii_uppercase())) & 0x1f
                    });
                }
                None => bytes.extend_from_slice(b"\\c"),
                Some(_) => {
                    i += 1;
                    unreadable = true;
                }
            },
            other => {
                bytes.push(b'\\');
                push(&mut bytes, other);
            }
        }
    }
    if let Some(nul) = bytes.iter().position(|b| *b == 0) {
        bytes.truncate(nul);
    }
    match String::from_utf8(bytes) {
        Ok(text) if !unreadable => text,
        _ => OPAQUE.to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::{
        BRUSH_DEPTH, BUDGET, Budget, Installed, LimitKind, OPAQUE, PANICS, ParamOp, ParseError,
        ParseLimit, ParseLimits, Segment, literal, nesting, options, parse, unbudgeted,
    };

    /// `f` run on this thread with a budget installed, as [`parse`]'s own thread has one.
    fn budgeted<T>(f: impl FnOnce() -> T) -> T {
        BUDGET.with_borrow_mut(|slot| {
            *slot = Some(Budget {
                steps_bound: u64::MAX,
                ms_bound: u64::MAX,
                depth_bound: u64::MAX,
                deadline: None,
                steps: 0,
                depth: 0,
            });
        });
        let _installed = Installed;
        f()
    }

    #[test]
    fn a_read_outside_a_parse_is_refused_never_unbounded() {
        let tokens =
            brush_parser::uncached_tokenize_str("echo a", &options().tokenizer_options()).unwrap();
        assert_eq!(nesting(&tokens), Err(unbudgeted()));
        assert_eq!(budgeted(|| nesting(&tokens)), Ok(0));
        assert_eq!(nesting(&tokens), Err(unbudgeted()), "the budget is removed");
    }

    fn writes(text: &str) -> Vec<Option<String>> {
        parse(text, ParseLimits::default())
            .unwrap()
            .commands
            .iter()
            .flat_map(|c| c.writes.iter().map(|w| literal(w)).collect::<Vec<_>>())
            .collect()
    }

    type Shape = (Vec<Option<String>>, Vec<Option<String>>);

    fn shape(text: &str) -> Shape {
        let script = parse(text, ParseLimits::default()).unwrap();
        let cmd = &script.commands[0];
        (
            cmd.words.iter().map(|w| literal(w)).collect(),
            cmd.writes.iter().map(|w| literal(w)).collect(),
        )
    }

    fn some(words: &[&str]) -> Vec<Option<String>> {
        words.iter().map(|w| Some((*w).to_owned())).collect()
    }

    /// The literal words of each command `text` holds, in order.
    fn commands(text: &str) -> Vec<Vec<Option<String>>> {
        parse(text, ParseLimits::default())
            .unwrap()
            .commands
            .iter()
            .map(|c| c.words.iter().map(|w| literal(w)).collect())
            .collect()
    }

    #[test]
    fn keeps_the_files_a_command_writes() {
        assert_eq!(
            writes("a > f 2>&1; b >> 'g h' 2>/dev/null"),
            some(&["f", "g h", "/dev/null"])
        );
        assert_eq!(writes("c >&out; d >&2; e &> log"), some(&["out", "log"]));
    }

    #[test]
    fn reads_a_glued_redirection_as_bash_does() {
        assert_eq!(
            shape("echo hi>out.txt"),
            (some(&["echo", "hi"]), some(&["out.txt"]))
        );
        assert_eq!(shape("cmd 2>err"), (some(&["cmd"]), some(&["err"])));
        assert_eq!(shape("cmd>>log"), (some(&["cmd"]), some(&["log"])));
        assert_eq!(shape("cmd<in"), (some(&["cmd"]), some(&[])));
        assert_eq!(shape("cmd&>both"), (some(&["cmd"]), some(&["both"])));
        assert_eq!(shape("cmd>&2"), (some(&["cmd"]), some(&[])));
        // A digit glued to a word is part of it, never a descriptor.
        assert_eq!(
            shape("echo hi2>err"),
            (some(&["echo", "hi2"]), some(&["err"]))
        );
        assert_eq!(
            parse("cat<<EOF\nx\nEOF", ParseLimits::default())
                .unwrap()
                .commands[0]
                .stdin
                .as_deref(),
            Some("x")
        );
    }

    /// A tilde naming a directory-stack entry keeps the text bash read it from, `+` included.
    #[test]
    fn keeps_a_directory_stack_tilde_as_written() {
        assert_eq!(shape("ls ~+2 ~3 ~-4").0, some(&["ls", "~+2", "~3", "~-4"]));
    }

    /// An empty double-quoted word is still one (empty) word; a line continuation inside quotes joins its lines.
    #[test]
    fn keeps_an_empty_quoted_word_and_joins_a_continued_line_inside_quotes() {
        assert_eq!(shape("echo \"\" x").0, some(&["echo", "", "x"]));
        assert_eq!(shape("echo \"ab\\\ncd\"").0, some(&["echo", "abcd"]));
    }

    /// `$(( … ))` reads as 0 unless a substitution inside it makes its value unknown.
    #[test]
    fn reads_arithmetic_as_zero_unless_it_holds_a_substitution() {
        use super::Segment;
        assert_eq!(shape("echo $((1 + 2))").0, some(&["echo", "0"]));
        let script = parse("echo $(( $(gh pr merge 5) + 1 ))", ParseLimits::default()).unwrap();
        let word = &script.commands[0].words[1];
        assert!(
            matches!(&word[0], Segment::Param { name, .. } if name == "(("),
            "{word:?}"
        );
        assert_eq!(literal(word), None);
    }

    /// The words `$'…'` gives, as bash's `ansicstr` decodes them.
    #[test]
    fn decodes_ansi_c_quoting_as_bash_does() {
        let word = |text: &str| shape(text).0.remove(0).unwrap();
        assert_eq!(word(r"$'\x67h'"), "gh");
        assert_eq!(word(r"$'\147\150'"), "gh");
        assert_eq!(word(r"$'\0147'"), "\x0c7");
        assert_eq!(word(r"$'\u0067h'"), "gh");
        assert_eq!(word(r"$'\U00000067h'"), "gh");
        assert_eq!(word(r"$'\u00e9'"), "é");
        assert_eq!(word(r"$'\xc3\xa9'"), "é");
        assert_eq!(word(r"$'a\nb\tc\rd'"), "a\nb\tc\rd");
        assert_eq!(word(r"$'\a\b\e\E\f\v'"), "\x07\x08\x1b\x1b\x0c\x0b");
        assert_eq!(word(r#"$'\\\'\"\?'"#), r#"\'"?"#);
        assert_eq!(word(r"$'\cA\c?\c\\'"), "\x01\x7f\x1c");
        // An escape bash does not know keeps its backslash; so do `\x` and `\u` without digits.
        assert_eq!(word(r"$'\q\xg\uz'"), r"\q\xg\uz");
        // The word ends at a NUL.
        assert_eq!(word(r"$'gh\0 pr'x"), "ghx");
        // Bytes that are no text, or a code point that is no character, cannot be read.
        assert_eq!(word(r"$'\xff'"), OPAQUE);
        assert_eq!(word(r"$'\ud800'"), OPAQUE);
        // Inside double quotes it is no quoting at all.
        assert_eq!(word(r#""$'\x67'""#), r"$'\x67'");
    }

    /// Pipes, heredocs, functions, `$(…)` and `${B:-x}`, each read into the model the rules walk.
    #[test]
    fn reads_pipes_heredocs_functions_and_expansions() {
        use super::{ParamOp, Segment};
        let script = parse("a x | b y |& c", ParseLimits::default()).unwrap();
        let c = &script.commands[2];
        let b = c.piped_from.as_deref().unwrap();
        assert_eq!(literal(&b.words[0]).as_deref(), Some("b"));
        assert_eq!(
            literal(&b.piped_from.as_deref().unwrap().words[0]).as_deref(),
            Some("a")
        );
        // A loop piped into reads it in its condition; `done < …` feeds that command too.
        let script = parse("p | while read l; do q; done < f", ParseLimits::default()).unwrap();
        let read = &script.commands[1];
        assert_eq!(literal(&read.words[0]).as_deref(), Some("read"));
        assert!(read.piped_from.is_some());
        assert_eq!(literal(&read.reads[0]).as_deref(), Some("f"));

        let script = parse(
            "bash <<-'EOF'\n\tgh pr merge 5\n\tEOF\n",
            ParseLimits::default(),
        )
        .unwrap();
        assert_eq!(script.commands[0].stdin.as_deref(), Some("gh pr merge 5"));

        let script = parse(
            "f() { g \"$@\"; }; function h { i; }",
            ParseLimits::default(),
        )
        .unwrap();
        let names: Vec<&str> = script.functions.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["f", "h"]);
        assert_eq!(script.commands[0].in_function.as_deref(), Some("f"));

        let script = parse("echo \"$(gh pr merge 5)\" ${B:-x}", ParseLimits::default()).unwrap();
        let words = &script.commands[0].words;
        let Segment::Sub {
            script: sub,
            quoted: true,
            proc_: false,
        } = &words[1][0]
        else {
            panic!("{:?}", words[1]);
        };
        assert_eq!(
            sub.commands[0]
                .words
                .iter()
                .map(|w| literal(w))
                .collect::<Vec<_>>(),
            some(&["gh", "pr", "merge", "5"])
        );
        let Segment::Param {
            name,
            op: Some(ParamOp::ColonDash),
            arg: Some(arg),
            ..
        } = &words[2][0]
        else {
            panic!("{:?}", words[2]);
        };
        assert_eq!(name, "B");
        assert_eq!(literal(&arg.commands[0].words[0]).as_deref(), Some("x"));
    }

    /// Each parameter form as the checker reads it: the operators it evaluates, every other one opaque, its name kept.
    #[test]
    fn reads_each_parameter_operator() {
        let first = |text: &str| -> (String, Option<ParamOp>) {
            let script = parse(text, ParseLimits::default()).unwrap();
            match &script.commands[0].words[1][0] {
                Segment::Param { name, op, .. } => (name.clone(), *op),
                other => panic!("{text}: {other:?}"),
            }
        };
        assert_eq!(
            first("echo ${x:?msg}"),
            ("x".to_owned(), Some(ParamOp::ColonQuestion))
        );
        assert_eq!(
            first("echo ${x?msg}"),
            ("x".to_owned(), Some(ParamOp::Question))
        );
        assert_eq!(first("echo ${#x}"), ("x".to_owned(), Some(ParamOp::Other)));
        assert_eq!(
            first("echo ${x:1:2}"),
            ("x".to_owned(), Some(ParamOp::Other))
        );
        assert_eq!(first("echo ${x@Q}"), ("x".to_owned(), Some(ParamOp::Other)));
    }

    /// A tilde word stays as written: `~`, `~user`, `~+` and `~-` are left to the rules that know the home directory.
    #[test]
    fn keeps_a_tilde_as_written() {
        assert_eq!(
            commands("ls ~ ~ann/x ~+ ~-"),
            vec![some(&["ls", "~", "~ann/x", "~+", "~-"])]
        );
    }

    /// A command read aside (a heredoc's substitutions) is no pipeline stage: the pipe still feeds its command.
    #[test]
    fn a_command_read_aside_keeps_the_pipe_on_its_command() {
        let script = parse("p | cat <<EOF | q\n$(x)\nEOF", ParseLimits::default()).unwrap();
        let words: Vec<Option<String>> = script
            .commands
            .iter()
            .map(|c| literal(&c.words[0]))
            .collect();
        assert_eq!(words, some(&["p", ":", "cat", "q"]));
        let piped = |at: usize| {
            script.commands[at]
                .piped_from
                .as_deref()
                .and_then(|c| literal(&c.words[0]))
        };
        assert_eq!(piped(1), None);
        assert_eq!(piped(2).as_deref(), Some("p"));
        assert_eq!(piped(3).as_deref(), Some("cat"));
    }

    /// A compound command's header is a command of its own, so what bash expands in it is checked; a loop over plain
    /// words reads its body once for each, its variable set before each turn.
    #[test]
    fn keeps_a_compound_header_as_a_command() {
        assert_eq!(
            commands("for x in a b; do echo $x; done"),
            vec![
                some(&["for", "x", "in", "a", "b"]),
                some(&["x=a"]),
                vec![Some("echo".to_owned()), None],
                some(&["x=b"]),
                vec![Some("echo".to_owned()), None]
            ]
        );
        assert_eq!(
            commands("for x in a *.ts; do echo $x; done"),
            vec![
                some(&["for", "x", "in", "a", "*.ts"]),
                vec![Some("echo".to_owned()), None]
            ]
        );
        assert_eq!(
            commands("case k in a|b) c;; esac"),
            vec![some(&["case", "k", "in", "a", "b"]), some(&["c"])]
        );
        assert_eq!(
            commands("[[ ! -f x && y == z ]]"),
            vec![some(&["[[", "!", "-f", "x", "&&", "y", "==", "z", "]]"])]
        );
    }

    /// What bash does not parse is refused with the parser's reason, never read as words.
    #[test]
    fn refuses_text_that_does_not_parse() {
        for text in [
            "echo 'open",
            "if a; then b",
            "a | | b",
            "echo $(",
            "cat <<EOF\nx",
        ] {
            let error = parse(text, ParseLimits::default()).unwrap_err();
            assert!(matches!(&error, ParseError::Syntax(_)), "{text}: {error:?}");
            assert!(
                error
                    .to_string()
                    .starts_with("the command does not parse ("),
                "{error}"
            );
        }
    }

    fn limit(text: &str, limits: ParseLimits) -> Option<LimitKind> {
        match parse(text, limits) {
            Err(ParseError::Limit(limit)) => Some(limit.limit),
            _ => None,
        }
    }

    #[test]
    fn stops_a_parse_past_a_bound() {
        let steps = ParseLimits {
            steps: Some(10),
            ..ParseLimits::default()
        };
        assert_eq!(limit(&"echo a; ".repeat(50), steps), Some(LimitKind::Steps));
        let ms = ParseLimits {
            ms: Some(0),
            ..ParseLimits::default()
        };
        assert_eq!(limit(&"echo a; ".repeat(5000), ms), Some(LimitKind::Ms));
        let depth = ParseLimits {
            depth: Some(2),
            ..ParseLimits::default()
        };
        let nested = "echo $(echo $(echo $(echo x)))";
        assert_eq!(limit(nested, depth), Some(LimitKind::Depth));
        assert_eq!(limit(nested, ParseLimits::default()), None);
    }

    /// A parameter default read as one word, once its command-line parse fails, still counts as a nesting level.
    #[test]
    fn a_default_read_as_one_word_counts_toward_depth() {
        let depth = ParseLimits {
            depth: Some(1),
            ..ParseLimits::default()
        };
        let nested = "echo ${a:-${b:-x} <}";
        assert_eq!(limit(nested, depth), Some(LimitKind::Depth));
        assert!(parse(nested, ParseLimits::default()).is_ok());
    }

    /// A syntax error inside a substitution is met once, however many defaults wrap it: none retries it as one word.
    #[test]
    fn a_substitution_s_syntax_error_under_nested_defaults_is_not_retried() {
        let n = 20;
        let text = format!("echo {}$(echo <){}", "${a:-".repeat(n), " x}".repeat(n));
        assert!(matches!(
            parse(&text, ParseLimits::default()),
            Err(ParseError::Syntax(_))
        ));
    }

    /// Nesting brush-parser would recurse into past the stack is refused before it is handed over, however it
    /// nests: compound commands, parentheses, `coproc`, `[[ ! … ]]`, substitutions; and a closer bash reads as a word
    /// hides no opener.
    #[test]
    fn refuses_pathological_nesting_before_parsing_it() {
        let n = 1000;
        let texts = [
            format!("{}x{}", "if a; then ".repeat(n), "; fi".repeat(n)),
            format!("{}x{}", "while a; do ".repeat(n), "; done".repeat(n)),
            format!("{}x{}", "case a in b) ".repeat(n), ";; esac".repeat(n)),
            format!("{}x;{}", "{ ".repeat(n), " };".repeat(n)),
            format!("{}x{}", "f() { ".repeat(n), "; }".repeat(n)),
            format!("{}x{}", "( ".repeat(n), " )".repeat(n)),
            format!(
                "{}x{}",
                "function f if a; then ".repeat(n),
                "; fi".repeat(n)
            ),
            format!("{}x{}", "time -p if a; then ".repeat(n), "; fi".repeat(n)),
            format!("{}a", "coproc ".repeat(n)),
            format!(
                "{{ {}x{} }}",
                "if a; then echo }; ".repeat(n),
                "; fi".repeat(n)
            ),
            format!("{}x{}", "if a; then echo >fi; ".repeat(n), "; fi".repeat(n)),
            format!("{}x{}", "if a; then a=(fi); ".repeat(n), "; fi".repeat(n)),
            format!("{}x{}", "case a in b|esac) ".repeat(n), ";; esac".repeat(n)),
            format!("[[ {}a ]]", "! ".repeat(n)),
            format!("echo {}x{}", "$(echo ".repeat(n), ")".repeat(n)),
            format!("echo {}x{}", "${X:-".repeat(n), "}".repeat(n)),
        ];
        for (at, text) in texts.iter().enumerate() {
            // The structure is counted before brush-parser sees it; the substitutions, by its tokenizer.
            if at < texts.len() - 2 {
                let tokens =
                    brush_parser::uncached_tokenize_str(text, &options().tokenizer_options())
                        .unwrap();
                let depth = budgeted(|| nesting(&tokens));
                assert!(
                    depth.as_ref().map_or(true, |d| *d > BRUSH_DEPTH),
                    "{depth:?}: {}",
                    &text[..40]
                );
            }
            assert_eq!(
                limit(text, ParseLimits::default()),
                Some(LimitKind::Depth),
                "{}",
                &text[..40]
            );
        }
        // A long flat text is no nesting.
        assert!(
            parse(
                "a && ".repeat(n).trim_end_matches("&& "),
                ParseLimits::default()
            )
            .is_ok()
        );
        assert!(
            parse(
                &format!("[[ a{} ]]", " && a".repeat(n)),
                ParseLimits::default()
            )
            .is_ok()
        );
        // Nor are many definitions in a row, a shell's whole rc: each closes what it opens.
        let definition = "f() {\n  if a; then echo } fi; fi\n  case $x in y|esac) z;; esac\n  [[ ( ! -f a ) ]] && b > done\n  while c; do d=(done); done\n}\n";
        assert!(parse(&definition.repeat(300), ParseLimits::default()).is_ok());
    }

    /// A panic inside the parse is a refusal, never a command let through or a crash of the check.
    #[test]
    fn a_parse_that_panics_is_refused() {
        let error = parse(PANICS, ParseLimits::default()).unwrap_err();
        assert!(matches!(error, ParseError::Thread(_)), "{error:?}");
        assert_eq!(error.to_string(), "the parser failed (it panicked)");
        assert!(parse("echo a", ParseLimits::default()).is_ok());
    }

    #[test]
    fn a_failed_parse_leaves_no_budget_behind() {
        let steps = ParseLimits {
            steps: Some(10),
            ..ParseLimits::default()
        };
        assert!(parse(&"echo a; ".repeat(50), steps).is_err());
        assert!(parse("echo a; echo b", ParseLimits::default()).is_ok());
    }

    #[test]
    fn a_parse_error_names_its_bound() {
        let e = ParseError::Limit(ParseLimit {
            limit: LimitKind::Steps,
            bound: 10,
        });
        assert_eq!(e.to_string(), "the parse passed its steps bound (10)");
    }

    #[test]
    fn a_function_redefinition_keeps_its_place() {
        let script = parse("f() { a; }\ng() { b; }\nf() { c; }", ParseLimits::default()).unwrap();
        let names: Vec<&str> = script.functions.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["f", "g"]);
        assert_eq!(
            literal(&script.functions[0].1[0].words[0]).as_deref(),
            Some("c")
        );
    }

    #[test]
    fn a_pipeline_shares_its_upstream_command() {
        let text = format!("{}a", "a | ".repeat(19_999));
        let script = parse(&text, ParseLimits::default()).unwrap();
        let last = script.commands.last().unwrap();
        let mut length = 1;
        let mut at = last.piped_from.as_deref();
        while let Some(c) = at {
            length += 1;
            at = c.piped_from.as_deref();
        }
        assert_eq!(length, 20_000);
    }
}
