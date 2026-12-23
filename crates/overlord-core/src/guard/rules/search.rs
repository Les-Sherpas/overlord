//! File operands of grep-family commands: options and patterns can look exactly like paths.

use crate::guard::Probe;

use super::channels::launch_store_paths;
use super::context::Check;

#[derive(Clone, Copy)]
pub(super) enum Search {
    GitGrep,
    Grep,
    Ripgrep,
}

/// The argument of a flag that consumes a value. All pattern flags replace the implicit positional pattern.
#[derive(Clone, Copy)]
enum Value {
    Text,
    Pattern,
    PatternsFile,
    OtherFile,
}

impl Search {
    pub(super) fn program(name: &str) -> Option<Self> {
        match name {
            "grep" | "egrep" | "fgrep" => Some(Self::Grep),
            "rg" => Some(Self::Ripgrep),
            _ => None,
        }
    }

    fn short(self, flag: char) -> Option<Value> {
        match flag {
            'e' => Some(Value::Pattern),
            'f' => Some(Value::PatternsFile),
            'A' | 'B' | 'C' | 'm' => Some(Value::Text),
            'D' | 'd' if matches!(self, Self::Grep) => Some(Value::Text),
            'E' | 'G' | 'M' | 'd' | 'g' | 'j' | 'r' | 't' | 'T'
                if matches!(self, Self::Ripgrep) =>
            {
                Some(Value::Text)
            }
            _ => None,
        }
    }

    fn long(self, flag: &str) -> Option<Value> {
        match flag {
            "--regexp" => Some(Value::Pattern),
            "--file" => Some(Value::PatternsFile),
            "--after-context" | "--before-context" | "--context" | "--max-count" => {
                Some(Value::Text)
            }
            _ => match self {
                Self::GitGrep => match flag {
                    "--max-depth" | "--threads" => Some(Value::Text),
                    _ => None,
                },
                Self::Grep => match flag {
                    "--exclude-from" => Some(Value::OtherFile),
                    "--binary-files" | "--devices" | "--directories" | "--exclude"
                    | "--exclude-dir" | "--group-separator" | "--include" | "--include-dir"
                    | "--label" => Some(Value::Text),
                    _ => None,
                },
                Self::Ripgrep => match flag {
                    "--ignore-file" | "--in" | "--in0" | "--hostname-bin" | "--pre" => {
                        Some(Value::OtherFile)
                    }
                    "--color"
                    | "--colors"
                    | "--context-separator"
                    | "--dfa-size-limit"
                    | "--encoding"
                    | "--engine"
                    | "--field-context-separator"
                    | "--field-match-separator"
                    | "--generate"
                    | "--glob"
                    | "--glob-not"
                    | "--hyperlink-format"
                    | "--iglob"
                    | "--max-bytes"
                    | "--max-columns"
                    | "--max-depth"
                    | "--maxdepth"
                    | "--max-filesize"
                    | "--path-separator"
                    | "--pre-glob"
                    | "--regex-size-limit"
                    | "--replace"
                    | "--sort"
                    | "--sortr"
                    | "--threads"
                    | "--type"
                    | "--type-add"
                    | "--type-clear"
                    | "--type-not" => Some(Value::Text),
                    _ => None,
                },
            },
        }
    }

    /// Long `--flag=value` or a short cluster ending at its first value-taking flag (`-iC2`, `-iC 2`).
    fn option(self, word: &str) -> Option<(Value, Option<&str>)> {
        if word.starts_with("--") {
            let (flag, value) = word
                .split_once('=')
                .map_or((word, None), |(flag, value)| (flag, Some(value)));
            return self.long(flag).map(|role| (role, value));
        }
        let flags = word.strip_prefix('-')?;
        flags.char_indices().find_map(|(i, flag)| {
            self.short(flag).map(|role| {
                let value = flags.get(i + flag.len_utf8()..).filter(|v| !v.is_empty());
                (role, value)
            })
        })
    }

    pub(super) fn launch_store(self, args: &[String], cwd: &str, probe: &dyn Probe) -> Check {
        // Explicit patterns may be interleaved with operands. Hold the first operand until we know its role.
        let mut first = None;
        let mut explicit = false;
        let mut options = true;
        let mut words = args.iter().map(String::as_str);
        while let Some(word) = words.next() {
            if options && word == "--" {
                options = false;
                continue;
            }
            if options && word.starts_with('-') && word != "-" {
                if let Some((role, attached)) = self.option(word) {
                    let value = attached.or_else(|| words.next());
                    explicit |= matches!(role, Value::Pattern | Value::PatternsFile);
                    if matches!(role, Value::PatternsFile | Value::OtherFile)
                        && let Some(hit) = launch_store_paths(value, cwd, probe)?
                    {
                        return Ok(Some(hit));
                    }
                }
                continue;
            }
            if !explicit && first.is_none() {
                first = Some(word);
            } else if let Some(hit) = launch_store_paths([word], cwd, probe)? {
                return Ok(Some(hit));
            }
        }
        Ok(launch_store_paths(first.filter(|_| explicit), cwd, probe)?)
    }
}
