//! The command tree without IO, and where an argv lands in it (help, a usage error, or a leaf). The tree is the verbs'
//! own ([`Group`], [`Leaf`], [`Opt`]); parsing, help and usage errors are `clap`'s, over a `Command` built from it at
//! each run. Only the groups an argv walks through are built whole: every other entry is its name and blurb, all help
//! and usage errors need of it.

pub mod argv;

use clap::error::ErrorKind;

pub use argv::{ArgValue, Opt, OptKind, Opts, ParsedArgs, flag_of};

use crate::Env;

/// A verb: its help, its options, and what the caller runs it with. The help's first paragraph (up to a blank line)
/// is the blurb its parent's listing shows; `-h` on the leaf and its MCP tool description show the whole text.
#[derive(Debug)]
pub struct Leaf<L> {
    pub help: String,
    pub opts: Opts,
    pub data: L,
}

/// One named child of a group; a hidden one runs but never shows in help, usage or the choice list.
#[derive(Debug)]
pub struct Entry<L> {
    pub name: String,
    pub hidden: bool,
    pub command: Command<L>,
}

#[derive(Debug)]
pub struct Group<L> {
    pub help: String,
    pub commands: Vec<Entry<L>>,
    /// A usage error at or below this group never repeats its argv (`overlord secret`: a value typed into argv, as a
    /// verb or an argument, stays out of logs).
    pub quiet_argv: bool,
}

#[derive(Debug)]
pub enum Command<L> {
    Group(Group<L>),
    Leaf(Leaf<L>),
}

impl<L> Command<L> {
    pub fn help(&self) -> &str {
        match self {
            Command::Group(group) => &group.help,
            Command::Leaf(leaf) => &leaf.help,
        }
    }

    /// The blurb a listing shows: the help's first paragraph.
    pub fn summary(&self) -> &str {
        help_summary(self.help())
    }
}

/// `help`'s first paragraph: the text before its first blank line.
fn help_summary(help: &str) -> &str {
    help.split_once("\n\n").map_or(help, |(first, _)| first)
}

impl<L> Group<L> {
    /// The entries help, usage and the choice list show: hidden ones excluded.
    pub fn visible(&self) -> impl Iterator<Item = &Entry<L>> {
        self.commands.iter().filter(|entry| !entry.hidden)
    }

    /// The entry named `name`, hidden ones included.
    pub fn find(&self, name: &str) -> Option<&Entry<L>> {
        self.commands.iter().find(|entry| entry.name == name)
    }

    pub fn find_mut(&mut self, name: &str) -> Option<&mut Entry<L>> {
        self.commands.iter_mut().find(|entry| entry.name == name)
    }
}

/// Where an argv lands.
#[derive(Debug)]
pub enum Resolved<'a, L> {
    /// stdout, exit 0.
    Help(String),
    /// stderr text, exit 2.
    Usage(String),
    Run {
        path: Vec<String>,
        leaf: &'a Leaf<L>,
        args: ParsedArgs,
    },
}

const QUIET_SAID: &str = "unrecognized or invalid arguments, not repeated here; see -h";

/// $COLUMNS when it is a positive integer, else the terminal's columns, else 80 (a pipe): the width help wraps at.
pub fn help_width(env: &Env, terminal_columns: Option<usize>) -> usize {
    env.get("COLUMNS")
        .and_then(|text| text.trim().parse::<usize>().ok())
        .filter(|&c| c > 0)
        .or(terminal_columns.filter(|&c| c > 0))
        .unwrap_or(80)
}

/// The terminal's columns when stdout is one.
pub fn terminal_columns() -> Option<usize> {
    rustix::termios::tcgetwinsize(std::io::stdout())
        .ok()
        .map(|size| usize::from(size.ws_col))
        .filter(|&c| c > 0)
}

/// An entry off the argv's walk: its name and blurb, all a listing or a choice list reads.
fn listed<L>(entry: &Entry<L>) -> clap::Command {
    clap::Command::new(entry.name.clone())
        .about(entry.command.summary().to_owned())
        .hide(entry.hidden)
}

/// A group's entries as `clap` commands: the one `walk` names next built whole, every other [`listed`].
fn children<L>(group: &Group<L>, walk: &[String]) -> Vec<clap::Command> {
    let (head, rest) = walk
        .split_first()
        .map_or((None, &[][..]), |(head, rest)| (Some(head), rest));
    group
        .commands
        .iter()
        .map(|entry| {
            if head == Some(&entry.name) {
                build(entry, rest)
            } else {
                listed(entry)
            }
        })
        .collect()
}

/// `entry` as a `clap` command, `walk` the argv after its name.
fn build<L>(entry: &Entry<L>, walk: &[String]) -> clap::Command {
    let cmd = listed(entry);
    match &entry.command {
        Command::Leaf(leaf) => {
            let mut index = 0;
            cmd.about(leaf.help.clone())
                .args_override_self(true)
                .args(leaf.opts.iter().map(|opt| {
                    if matches!(opt.kind, OptKind::Positional { .. }) {
                        index += 1;
                    }
                    argv::arg(opt, index)
                }))
        }
        Command::Group(group) => cmd
            .subcommand_required(true)
            .subcommands(children(group, walk)),
    }
}

/// The tree as `clap` reads an argv that walks through `walk`, laid out at `width` columns, built (bin names set).
fn root_command<L>(root: &Group<L>, prog: &str, walk: &[String], width: usize) -> clap::Command {
    let mut cmd = clap::Command::new(prog.to_owned())
        .bin_name(prog.to_owned())
        .about(root.help.clone())
        .subcommand_required(true)
        .disable_help_subcommand(true)
        .term_width(width)
        .subcommands(children(root, walk));
    cmd.build();
    cmd
}

/// How far `argv` walks into the tree from `root`: the names of the groups and leaf it enters, whether one of them is
/// quiet, and the leaf when it ends on one.
fn walk<'a, 'v, L>(
    root: &'a Group<L>,
    argv: &'v [String],
) -> (&'v [String], bool, Option<&'a Leaf<L>>) {
    let mut group = root;
    let mut quiet = root.quiet_argv;
    for (depth, word) in argv.iter().enumerate() {
        let Some(entry) = group.find(word) else {
            return (argv.get(..depth).unwrap_or_default(), quiet, None);
        };
        match &entry.command {
            Command::Group(next) => {
                quiet = quiet || next.quiet_argv;
                group = next;
            }
            Command::Leaf(leaf) => {
                return (argv.get(..=depth).unwrap_or_default(), quiet, Some(leaf));
            }
        }
    }
    (argv, quiet, None)
}

/// The built command at `names` under `cmd` (as far as they name one), owned: `clap` formats with a `&mut`.
fn descend(cmd: &clap::Command, names: &[String]) -> clap::Command {
    let mut at = cmd;
    for name in names {
        match at.find_subcommand(name) {
            Some(sub) => at = sub,
            None => break,
        }
    }
    at.clone()
}

/// `message` as a usage error of the command at `names` (`["doctor"]`): its usage line follows.
fn usage_error(cmd: &clap::Command, names: &[String], kind: ErrorKind, message: &str) -> String {
    clap::Error::raw(kind, message)
        .format(&mut descend(cmd, names))
        .render()
        .to_string()
}

/// Walk `argv` from `root` (named `prog`) and parse the leaf it ends on: help, a usage error (naming the group or leaf
/// the walk stopped in), or the leaf with its values.
pub fn resolve<'a, L>(
    root: &'a Group<L>,
    prog: &str,
    argv: &[String],
    width: usize,
) -> Resolved<'a, L> {
    let (names, quiet, leaf) = walk(root, argv);
    let cmd = root_command(root, prog, names, width);
    let matches = match cmd
        .clone()
        .try_get_matches_from(std::iter::once(prog.to_owned()).chain(argv.iter().cloned()))
    {
        Ok(matches) => matches,
        Err(e) if e.kind() == ErrorKind::DisplayHelp => {
            return Resolved::Help(e.render().to_string());
        }
        Err(e)
            if quiet
                && !matches!(
                    e.kind(),
                    ErrorKind::MissingRequiredArgument | ErrorKind::MissingSubcommand
                ) =>
        {
            return Resolved::Usage(usage_error(&cmd, names, e.kind(), QUIET_SAID));
        }
        Err(e) => return Resolved::Usage(e.render().to_string()),
    };
    let mut at = &matches;
    for name in names {
        match at.subcommand_matches(name) {
            Some(sub) => at = sub,
            None => break,
        }
    }
    match leaf {
        Some(leaf) => Resolved::Run {
            path: std::iter::once(prog.to_owned())
                .chain(names.iter().cloned())
                .collect(),
            leaf,
            args: argv::parsed(&leaf.opts, at),
        },
        // `subcommand_required` on every group: a parse that succeeded ended on a leaf.
        None => Resolved::Usage(usage_error(
            &cmd,
            names,
            ErrorKind::MissingSubcommand,
            "a subcommand is required",
        )),
    }
}

/// A usage error a leaf's own code found (`message`), as a parse error of the leaf at `path` (`["doctor"]`) prints:
/// `error: <message>`, then its usage line, laid out at `width` columns.
pub fn leaf_usage_error<L>(
    root: &Group<L>,
    prog: &str,
    path: &[String],
    message: &str,
    width: usize,
) -> String {
    let (names, _, _) = walk(root, path);
    let cmd = root_command(root, prog, names, width);
    usage_error(&cmd, names, ErrorKind::ValueValidation, message)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    fn argv(tokens: &[&str]) -> Vec<String> {
        tokens.iter().map(|t| (*t).to_owned()).collect()
    }

    fn entry(name: &str, command: Command<()>) -> Entry<()> {
        Entry {
            name: name.to_owned(),
            hidden: false,
            command,
        }
    }

    fn group(help: &str, commands: Vec<Entry<()>>) -> Command<()> {
        Command::Group(Group {
            help: help.to_owned(),
            commands,
            quiet_argv: false,
        })
    }

    fn leaf(help: &str, opts: Opts) -> Command<()> {
        Command::Leaf(Leaf {
            help: help.to_owned(),
            opts,
            data: (),
        })
    }

    fn opts() -> Opts {
        vec![
            Opt::string("name").required(),
            Opt::strings("state").choices(["a", "b"]),
            Opt::flag("all"),
            Opt::int("limit").default_int(20),
            Opt::string("sender").flag_name("--from"),
            Opt::positional("names").many(),
        ]
    }

    fn tree() -> Group<()> {
        let mut secret = group(
            "secrets",
            vec![entry(
                "set",
                leaf("set one", vec![Opt::positional("value")]),
            )],
        );
        if let Command::Group(g) = &mut secret {
            g.quiet_argv = true;
        }
        Group {
            help: "the tool".to_owned(),
            commands: vec![
                entry(
                    "go",
                    leaf("go somewhere\n\nThe whole story: where it goes.", opts()),
                ),
                entry(
                    "inner",
                    group(
                        "an inner group",
                        vec![entry(
                            "deep",
                            group("deeper", vec![entry("go", leaf("go", Vec::new()))]),
                        )],
                    ),
                ),
                entry("secret", secret),
                Entry {
                    name: "daemon".to_owned(),
                    hidden: true,
                    command: leaf("the daemon", vec![Opt::flag("now")]),
                },
            ],
            quiet_argv: false,
        }
    }

    fn run(t: &Group<()>, tokens: &[&str]) -> ParsedArgs {
        match resolve(t, "overlord", &argv(tokens), 80) {
            Resolved::Run { args, .. } => args,
            other => panic!("{tokens:?}: {other:?}"),
        }
    }

    fn usage(t: &Group<()>, tokens: &[&str]) -> String {
        match resolve(t, "overlord", &argv(tokens), 80) {
            Resolved::Usage(text) => text,
            other => panic!("{tokens:?}: {other:?}"),
        }
    }

    fn help_of(t: &Group<()>, tokens: &[&str]) -> String {
        match resolve(t, "overlord", &argv(tokens), 80) {
            Resolved::Help(text) => text,
            other => panic!("{tokens:?}: {other:?}"),
        }
    }

    fn strs(values: &[&str]) -> ArgValue {
        ArgValue::Strs(argv(values))
    }

    #[test]
    fn every_form_of_option_and_positional_parses_in_declaration_order() {
        let t = tree();
        let parsed = run(
            &t,
            &[
                "go", "--name=n", "--state", "a", "--state", "b", "--all", "--from", "me", "x",
                "--", "-y",
            ],
        );
        assert_eq!(
            parsed,
            ParsedArgs(vec![
                ("name".into(), ArgValue::Str("n".into())),
                ("state".into(), strs(&["a", "b"])),
                ("all".into(), ArgValue::Bool(true)),
                ("limit".into(), ArgValue::Int(20)),
                ("sender".into(), ArgValue::Str("me".into())),
                ("names".into(), strs(&["x", "-y"])),
            ])
        );
        let parsed = run(
            &t,
            &["go", "--name", "a", "--name", "b", "--limit", "-3", "x"],
        );
        assert_eq!(parsed.str("name"), Some("b"));
        assert_eq!(parsed.int("limit"), Some(-3));
        assert_eq!(parsed.get("state"), &ArgValue::Absent);
        assert_eq!(parsed.get("sender"), &ArgValue::Absent);
        assert!(!parsed.flag("all"));
    }

    #[test]
    fn a_bad_argv_is_a_usage_error_naming_what_is_wrong() {
        let t = tree();
        // A missing or unexpected argument prints the leaf's usage; a bad value names the option and its choices.
        for (tokens, said, with_usage) in [
            (&["go", "x"][..], "--name <NAME>", true),
            (&["go", "--name", "n"], "<names>", true),
            (
                &["go", "--name", "n", "--bogus", "x"],
                "unexpected argument '--bogus'",
                true,
            ),
            (
                &["go", "--name", "n", "--state", "c", "x"],
                "invalid value 'c' for '--state <STATE>'",
                false,
            ),
            (
                &["go", "--name", "n", "--limit", "x", "y"],
                "invalid value 'x' for '--limit <LIMIT>'",
                false,
            ),
            (
                &["go", "--name", "n", "--all=yes", "x"],
                "unexpected value 'yes' for '--all'",
                true,
            ),
        ] {
            let text = usage(&t, tokens);
            assert!(text.starts_with("error: "), "{tokens:?}: {text}");
            assert!(text.contains(said), "{tokens:?}: {text}");
            assert_eq!(
                text.contains("Usage: overlord go "),
                with_usage,
                "{tokens:?}: {text}"
            );
        }
    }

    #[test]
    fn a_usage_error_inside_a_group_names_that_group() {
        let t = tree();
        let missing = usage(&t, &["inner"]);
        assert!(
            missing.contains("Usage: overlord inner <COMMAND>"),
            "{missing}"
        );
        let unknown = usage(&t, &["inner", "deep", "nope"]);
        assert!(
            unknown.contains("unrecognized subcommand 'nope'"),
            "{unknown}"
        );
        assert!(
            unknown.contains("Usage: overlord inner deep <COMMAND>"),
            "{unknown}"
        );
        assert!(usage(&t, &[]).contains("Usage: overlord <COMMAND>"));
    }

    #[test]
    fn help_behind_a_group_prints_that_groups_help_at_any_depth() {
        let t = tree();
        let root = help_of(&t, &["-h"]);
        assert!(root.contains("Usage: overlord <COMMAND>"), "{root}");
        assert!(root.contains("go      go somewhere"), "{root}");
        let deep = help_of(&t, &["inner", "deep", "--help"]);
        assert!(
            deep.starts_with("deeper\n\nUsage: overlord inner deep <COMMAND>"),
            "{deep}"
        );
        let go = help_of(&t, &["go", "-h"]);
        assert!(go.contains("--state <STATE>"), "{go}");
        assert!(go.contains("[possible values: a, b]"), "{go}");
        assert!(go.contains("The whole story: where it goes."), "{go}");
        assert!(!root.contains("The whole story"), "{root}");
    }

    #[test]
    fn a_hidden_entry_runs_but_never_shows() {
        let t = tree();
        match resolve(&t, "overlord", &argv(&["daemon", "--now"]), 80) {
            Resolved::Run { path, leaf, args } => {
                assert_eq!(path, ["overlord", "daemon"]);
                assert_eq!(leaf.help, "the daemon");
                assert!(args.flag("now"));
            }
            other => panic!("{other:?}"),
        }
        assert!(!help_of(&t, &["-h"]).contains("daemon"));
        assert!(!usage(&t, &["bogus"]).contains("daemon"));
    }

    #[test]
    fn a_quiet_group_hides_what_was_typed_but_names_a_missing_argument() {
        let t = tree();
        let typed = usage(&t, &["secret", "s3cr3t"]);
        assert!(!typed.contains("s3cr3t"), "{typed}");
        assert!(typed.contains(QUIET_SAID), "{typed}");
        assert!(
            typed.contains("Usage: overlord secret <COMMAND>"),
            "{typed}"
        );
        let extra = usage(&t, &["secret", "set", "a", "s3cr3t"]);
        assert!(!extra.contains("s3cr3t"), "{extra}");
        assert!(extra.contains("Usage: overlord secret set"), "{extra}");
        assert!(usage(&t, &["secret", "set"]).contains("<value>"));
    }

    #[test]
    fn a_leafs_own_usage_error_prints_its_usage_line() {
        let text = leaf_usage_error(
            &tree(),
            "overlord",
            &argv(&["go"]),
            "--from takes a name",
            80,
        );
        assert!(text.starts_with("error: --from takes a name\n"), "{text}");
        assert!(text.contains("Usage: overlord go "), "{text}");
    }

    #[test]
    fn help_width_reads_columns_then_the_terminal_then_80() {
        assert_eq!(
            help_width(&Env::empty().with("COLUMNS", "120"), Some(90)),
            120
        );
        assert_eq!(help_width(&Env::empty().with("COLUMNS", "x"), Some(90)), 90);
        assert_eq!(help_width(&Env::empty(), None), 80);
    }
}
