//! argv as the guards read it: a program's operands past its value flags, one flag's value, gh's
//! command path.

/// The value flags gh takes, so their value is never read as a verb or an operand.
pub(crate) const GH_VALUES: [&str; 10] = [
    "-R",
    "--repo",
    "--hostname",
    "--json",
    "-q",
    "--jq",
    "-t",
    "--template",
    "-H",
    "--header",
];

/// A value option's spellings: a short one takes `-X v` and `-Xv`, a long one `--x v` and `--x=v`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ValueOption {
    pub short: &'static [&'static str],
    pub long: &'static [&'static str],
}

/// `gh api`'s method.
pub(crate) const GH_API_METHOD: ValueOption = ValueOption {
    long: &["--method"],
    short: &["-X"],
};
/// `gh api`'s fields: any of them sends a body.
pub(crate) const GH_API_FIELD: ValueOption = ValueOption {
    long: &["--field", "--raw-field"],
    short: &["-f", "-F"],
};
/// `gh api`'s body file: it sends one too.
pub(crate) const GH_API_INPUT: ValueOption = ValueOption {
    long: &["--input"],
    short: &[],
};

/// A program's operands: its words past its options, and every word after `--`; an option in `values` takes the next
/// word with it.
pub fn positionals(args: &[String], values: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            out.extend(args.iter().skip(i + 1).cloned());
            break;
        }
        if values.contains(&a.as_str()) {
            i += 1;
        } else if !a.starts_with('-') {
            out.push(a.clone());
        }
        i += 1;
    }
    out
}

/// Whether one of `flags` (`--help`, `-h`) stands in `args` as a flag of its own, before any `--`: never as the value
/// of the word before it, which any flag spelled without `=` may take (cobra's string flags take `-h` too). A help
/// request after a boolean flag reads as a value: refused, never let through.
pub(crate) fn stands_alone(args: &[String], flags: &[&str]) -> bool {
    let mut before: Option<&str> = None;
    for a in args {
        if a == "--" {
            return false;
        }
        let takes = before.is_some_and(|b| b.starts_with('-') && !b.contains('='));
        if flags.contains(&a.as_str()) && !takes {
            return true;
        }
        before = Some(a);
    }
    false
}

/// `--name value` or `--name=value` in `args`, its last occurrence as an argument parser keeps it; `None` when absent.
pub(crate) fn option_value(args: &[String], name: &str) -> Option<String> {
    let at = args.iter().rposition(|arg| {
        arg == name || arg.strip_prefix(name).is_some_and(|r| r.starts_with('='))
    })?;
    let a = args.get(at)?;
    match a.split_once('=') {
        Some((_, value)) => Some(value.to_owned()),
        None => args.get(at + 1).cloned(),
    }
}

/// The value `args[at]` gives in one of an option's spellings, and the index of the last word it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OptionAt {
    pub value: Option<String>,
    pub end: usize,
}

/// The value `args[at]` gives in one of `option`'s spellings, and the index of the last word it took; `None` for none.
pub(crate) fn option_at(args: &[String], at: usize, option: &ValueOption) -> Option<OptionAt> {
    let a = args.get(at).map_or("", String::as_str);
    if option.short.contains(&a) || option.long.contains(&a) {
        return Some(OptionAt {
            value: args.get(at + 1).cloned(),
            end: at + 1,
        });
    }
    if let Some(value) = option
        .long
        .iter()
        .find_map(|flag| a.strip_prefix(flag).and_then(|r| r.strip_prefix('=')))
    {
        return Some(OptionAt {
            value: Some(value.to_owned()),
            end: at,
        });
    }
    option
        .short
        .iter()
        .find_map(|flag| a.strip_prefix(flag).filter(|r| !r.is_empty()))
        .map(|value| OptionAt {
            value: Some(value.to_owned()),
            end: at,
        })
}

/// `args` with gh's command path first, as cobra hands them to the command it finds: the first two words it takes for
/// commands lead, the rest follow in order. Cobra skips a flag and, unless it is a short cluster or a long flag with
/// `=`, the word after it (a flag it does not know at that level, it takes for one with a value); `--` ends the path.
/// `None` when the path already leads. A guard reads gh both ways: `gh pr -b x merge 5` merges.
pub(crate) fn gh_command_args(args: &[String]) -> Option<Vec<String>> {
    let mut path: Vec<usize> = Vec::new();
    let mut i = 0;
    while path.len() < 2
        && let Some(a) = args.get(i)
    {
        if a == "--" {
            break;
        }
        if !a.starts_with('-') {
            path.push(i);
        } else if !a.contains('=') && (a.starts_with("--") || a.encode_utf16().count() == 2) {
            i += 1;
        }
        i += 1;
    }
    if path.iter().enumerate().all(|(k, at)| *at == k) {
        return None;
    }
    let lead = path
        .iter()
        .map(|at| args.get(*at).cloned().unwrap_or_default());
    let rest = args
        .iter()
        .enumerate()
        .filter(|(j, _)| !path.contains(j))
        .map(|(_, a)| a.clone());
    Some(lead.chain(rest).collect())
}
