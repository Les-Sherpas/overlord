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

#[cfg(test)]
mod tests {
    use super::{
        GH_API_METHOD, GH_VALUES, OptionAt, gh_command_args, option_at, option_value, positionals,
        stands_alone,
    };

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn positionals_skip_options_and_their_values() {
        assert_eq!(
            positionals(&argv(&["-R", "o/r", "pr", "--", "-x"]), &GH_VALUES),
            argv(&["pr", "-x"])
        );
    }

    #[test]
    fn option_value_reads_both_spellings() {
        assert_eq!(
            option_value(&argv(&["--slug=s"]), "--slug").as_deref(),
            Some("s")
        );
        assert_eq!(
            option_value(&argv(&["--slug", "s"]), "--slug").as_deref(),
            Some("s")
        );
        assert_eq!(option_value(&argv(&["--id", "s"]), "--slug"), None);
        // Repeated, the last one counts, as the CLI's parser keeps it.
        assert_eq!(
            option_value(&argv(&["--slug", "a", "--slug=b"]), "--slug").as_deref(),
            Some("b")
        );
        assert_eq!(
            option_value(&argv(&["--slug=a", "--slug", "b"]), "--slug").as_deref(),
            Some("b")
        );
    }

    #[test]
    fn stands_alone_never_reads_a_flag_s_value_as_a_flag() {
        let help = ["--help", "-h"];
        assert!(stands_alone(&argv(&["pr", "merge", "--help"]), &help));
        assert!(stands_alone(&argv(&["-h"]), &help));
        assert!(stands_alone(&argv(&["--subject=x", "-h"]), &help));
        assert!(!stands_alone(
            &argv(&["pr", "merge", "--subject", "-h"]),
            &help
        ));
        assert!(!stands_alone(&argv(&["-t", "--help"]), &help));
        assert!(!stands_alone(&argv(&["pr", "merge", "--", "-h"]), &help));
        assert!(!stands_alone(&argv(&["pr", "merge", "5"]), &help));
    }

    #[test]
    fn option_at_reads_glued_and_separate_values() {
        assert_eq!(
            option_at(&argv(&["-Xput"]), 0, &GH_API_METHOD),
            Some(OptionAt {
                value: Some("put".to_owned()),
                end: 0
            })
        );
        assert_eq!(
            option_at(&argv(&["--method", "GET"]), 0, &GH_API_METHOD),
            Some(OptionAt {
                value: Some("GET".to_owned()),
                end: 1
            })
        );
    }

    #[test]
    fn gh_command_args_puts_the_path_first() {
        assert_eq!(gh_command_args(&argv(&["pr", "merge", "5"])), None);
        assert_eq!(
            gh_command_args(&argv(&["pr", "-b", "x", "merge", "5"])),
            Some(argv(&["pr", "merge", "-b", "x", "5"]))
        );
        assert_eq!(
            gh_command_args(&argv(&["-R", "o/r", "pr", "merge"])),
            Some(argv(&["pr", "merge", "-R", "o/r"]))
        );
        // A long flag with `=` and a short cluster take no word after them.
        assert_eq!(
            gh_command_args(&argv(&["pr", "--body=x", "-b", "body", "merge", "5"])),
            Some(argv(&["pr", "merge", "--body=x", "-b", "body", "5"]))
        );
        assert_eq!(
            gh_command_args(&argv(&["pr", "-sx", "-b", "body", "merge"])),
            Some(argv(&["pr", "merge", "-sx", "-b", "body"]))
        );
    }
}
