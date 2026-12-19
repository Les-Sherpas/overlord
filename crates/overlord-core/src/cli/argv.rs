//! A leaf's options as the verbs declare them ([`Opt`]), each one a `clap` argument (`arg`), and the values `clap`
//! matched, read back in declaration order (`parsed`): `--flag value` and `--flag=value`, repeated options, choices,
//! ints (negative ones too), one, an optional or a `+` positional, `--` ending the options.

use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, ArgMatches, value_parser};

/// What an option is, and the settings that kind takes.
#[derive(Clone, Debug, PartialEq)]
pub enum OptKind {
    /// `--x VALUE`: absent and without default, it reads [`ArgValue::Absent`].
    String {
        required: bool,
        default: Option<String>,
        choices: Option<Vec<String>>,
    },
    /// Repeatable: absent and not required, it reads [`ArgValue::Absent`].
    Strings {
        required: bool,
        choices: Option<Vec<String>>,
    },
    /// `--x`: false unless given.
    Flag,
    /// `--x=true` or `--x=false`: absent unless given, so a verb tells "not named" from `false` ([`ParsedArgs::bool`]).
    Bool,
    /// `--x N`.
    Int {
        required: bool,
        default: Option<i64>,
    },
    /// One positional, `nargs="+"` with `many`, or `nargs="?"` with `optional` (absent, it reads
    /// [`ArgValue::Absent`]).
    Positional {
        many: bool,
        optional: bool,
        choices: Option<Vec<String>>,
    },
}

/// One option of a leaf, keyed as the handlers read it (`dryRun`, `sender`, `names`).
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub key: String,
    pub kind: OptKind,
    pub help: String,
    /// The flag as typed, when it is not the kebab-case of the key (`--from` for `sender`).
    pub flag: Option<String>,
    /// The most characters a String value may hold, for the schema a tool shows; the verb checks it itself.
    pub max_chars: Option<usize>,
    /// Strings only: an empty list from a tool names the value `--flag=` (one empty entry), so a verb can read it as
    /// "clear the list"; without it an empty list sends nothing.
    pub clearable: bool,
}

impl Opt {
    fn new(key: &str, kind: OptKind) -> Opt {
        Opt {
            key: key.to_owned(),
            kind,
            help: String::new(),
            flag: None,
            max_chars: None,
            clearable: false,
        }
    }

    pub fn string(key: &str) -> Opt {
        Opt::new(
            key,
            OptKind::String {
                required: false,
                default: None,
                choices: None,
            },
        )
    }

    pub fn strings(key: &str) -> Opt {
        Opt::new(
            key,
            OptKind::Strings {
                required: false,
                choices: None,
            },
        )
    }

    pub fn flag(key: &str) -> Opt {
        Opt::new(key, OptKind::Flag)
    }

    pub fn bool(key: &str) -> Opt {
        Opt::new(key, OptKind::Bool)
    }

    pub fn int(key: &str) -> Opt {
        Opt::new(
            key,
            OptKind::Int {
                required: false,
                default: None,
            },
        )
    }

    pub fn positional(key: &str) -> Opt {
        Opt::new(
            key,
            OptKind::Positional {
                many: false,
                optional: false,
                choices: None,
            },
        )
    }

    #[must_use]
    pub fn help(mut self, text: impl Into<String>) -> Opt {
        self.help = text.into();
        self
    }

    /// The flag as typed, when it is not the kebab-case of the key: `--from` for key `sender`. Long flags only: a
    /// single-dash name is a declaration bug (debug builds assert).
    #[must_use]
    pub fn flag_name(mut self, flag: &str) -> Opt {
        debug_assert!(
            flag.len() > 2 && flag.starts_with("--"),
            "flag_name({flag:?}) on {}: a long flag, `--name`",
            self.key
        );
        self.flag = Some(flag.to_owned());
        self
    }

    /// String, Strings and Int only; on any other kind it is a declaration bug (debug builds assert).
    #[must_use]
    pub fn required(mut self) -> Opt {
        match &mut self.kind {
            OptKind::String { required, .. }
            | OptKind::Strings { required, .. }
            | OptKind::Int { required, .. } => *required = true,
            OptKind::Flag | OptKind::Bool | OptKind::Positional { .. } => {
                debug_assert!(false, "required() on {:?} {}", self.kind, self.key);
            }
        }
        self
    }

    /// Strings only: an empty list sent by a tool is the empty entry `--flag=`, which the verb reads as a clear.
    #[must_use]
    pub fn clearable(mut self) -> Opt {
        if matches!(self.kind, OptKind::Strings { .. }) {
            self.clearable = true;
        } else {
            debug_assert!(false, "clearable() on {:?} {}", self.kind, self.key);
        }
        self
    }

    /// String only: the most characters its value may hold.
    #[must_use]
    pub fn max_chars(mut self, n: usize) -> Opt {
        if matches!(self.kind, OptKind::String { .. }) {
            self.max_chars = Some(n);
        } else {
            debug_assert!(false, "max_chars() on {:?} {}", self.kind, self.key);
        }
        self
    }

    /// String only.
    #[must_use]
    pub fn default_str(mut self, v: &str) -> Opt {
        if let OptKind::String { default, .. } = &mut self.kind {
            *default = Some(v.to_owned());
        } else {
            debug_assert!(false, "default_str() on {:?} {}", self.kind, self.key);
        }
        self
    }

    /// Int only.
    #[must_use]
    pub fn default_int(mut self, v: i64) -> Opt {
        if let OptKind::Int { default, .. } = &mut self.kind {
            *default = Some(v);
        } else {
            debug_assert!(false, "default_int() on {:?} {}", self.kind, self.key);
        }
        self
    }

    /// String, Strings and Positional only.
    #[must_use]
    pub fn choices<I: IntoIterator<Item = S>, S: Into<String>>(mut self, c: I) -> Opt {
        match &mut self.kind {
            OptKind::String { choices, .. }
            | OptKind::Strings { choices, .. }
            | OptKind::Positional { choices, .. } => {
                *choices = Some(c.into_iter().map(Into::into).collect());
            }
            OptKind::Flag | OptKind::Bool | OptKind::Int { .. } => {
                debug_assert!(false, "choices() on {:?} {}", self.kind, self.key);
            }
        }
        self
    }

    /// Positional only: one value or more.
    #[must_use]
    pub fn many(mut self) -> Opt {
        if let OptKind::Positional { many, .. } = &mut self.kind {
            *many = true;
        } else {
            debug_assert!(false, "many() on {:?} {}", self.kind, self.key);
        }
        self
    }

    /// Positional only: none or one.
    #[must_use]
    pub fn optional(mut self) -> Opt {
        if let OptKind::Positional { optional, .. } = &mut self.kind {
            *optional = true;
        } else {
            debug_assert!(false, "optional() on {:?} {}", self.kind, self.key);
        }
        self
    }
}

pub type Opts = Vec<Opt>;

/// One parsed value: `Absent` for an option not given and with no default.
#[derive(Clone, Debug, PartialEq)]
pub enum ArgValue {
    Absent,
    Str(String),
    Strs(Vec<String>),
    Int(i64),
    Bool(bool),
}

/// A leaf's parsed options, in declaration order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ParsedArgs(pub Vec<(String, ArgValue)>);

impl ParsedArgs {
    /// [`ArgValue::Absent`] for an unknown key.
    pub fn get(&self, key: &str) -> &ArgValue {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map_or(&ArgValue::Absent, |(_, v)| v)
    }

    /// A string option, or a non-`many` positional.
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            ArgValue::Str(s) => Some(s),
            _ => None,
        }
    }

    /// An `append` option, or a `many` positional.
    pub fn strs(&self, key: &str) -> Option<&[String]> {
        match self.get(key) {
            ArgValue::Strs(v) => Some(v),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        match self.get(key) {
            ArgValue::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), ArgValue::Bool(true))
    }

    /// A [`OptKind::Bool`] option: `None` when not given.
    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key) {
            ArgValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Replace the value under `key`, or append it (keyed verbs add `key`).
    pub fn insert(&mut self, key: &str, value: ArgValue) {
        if let Some(slot) = self.0.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        } else {
            self.0.push((key.to_owned(), value));
        }
    }
}

/// `opt.flag`, else `--` and the key in kebab-case (`dryRun` → `--dry-run`).
pub fn flag_of(opt: &Opt) -> String {
    if let Some(flag) = &opt.flag {
        return flag.clone();
    }
    let mut out = String::with_capacity(opt.key.len() + 4);
    out.push_str("--");
    for c in opt.key.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The value's name in help: the key upper-cased, a `_` before each capital (`dryRun` → `DRY_RUN`).
pub(crate) fn metavar_of(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
        }
        out.extend(c.to_uppercase());
    }
    out
}

/// `opt` as a `clap` argument; `index` is its place among the leaf's positionals (from 1).
pub(crate) fn arg(opt: &Opt, index: usize) -> Arg {
    let arg = Arg::new(opt.key.clone()).help(opt.help.clone());
    let choices = |arg: Arg, choices: &Option<Vec<String>>| match choices {
        Some(choices) => arg.value_parser(PossibleValuesParser::new(choices.clone())),
        None => arg,
    };
    if let OptKind::Positional {
        many,
        optional,
        choices: listed,
    } = &opt.kind
    {
        let arg = arg
            .index(index)
            .value_name(opt.key.clone())
            .required(!optional);
        let arg = if *many {
            arg.num_args(1..).action(ArgAction::Append)
        } else {
            arg.action(ArgAction::Set)
        };
        return choices(arg, listed);
    }
    let flag = flag_of(opt);
    let arg = arg.long(flag.trim_start_matches('-').to_owned());
    match &opt.kind {
        OptKind::Flag => arg.action(ArgAction::SetTrue),
        OptKind::Bool => arg
            .value_name("true|false")
            .action(ArgAction::Set)
            .value_parser(value_parser!(bool)),
        OptKind::String {
            required,
            default,
            choices: listed,
        } => {
            let arg = arg
                .value_name(metavar_of(&opt.key))
                .action(ArgAction::Set)
                .required(*required);
            let arg = match default {
                Some(default) => arg.default_value(default.clone()),
                None => arg,
            };
            choices(arg, listed)
        }
        OptKind::Strings {
            required,
            choices: listed,
        } => choices(
            arg.value_name(metavar_of(&opt.key))
                .action(ArgAction::Append)
                .required(*required),
            listed,
        ),
        OptKind::Int { required, default } => {
            let arg = arg
                .value_name(metavar_of(&opt.key))
                .action(ArgAction::Set)
                .required(*required)
                .allow_negative_numbers(true)
                .value_parser(value_parser!(i64));
            match default {
                Some(default) => arg.default_value(default.to_string()),
                None => arg,
            }
        }
        OptKind::Positional { .. } => arg,
    }
}

/// The values `matches` holds for `opts`, in declaration order.
pub(crate) fn parsed(opts: &[Opt], matches: &ArgMatches) -> ParsedArgs {
    let strs = |key: &str| {
        matches
            .get_many::<String>(key)
            .map_or(ArgValue::Absent, |values| {
                ArgValue::Strs(values.cloned().collect())
            })
    };
    ParsedArgs(
        opts.iter()
            .map(|opt| {
                let key = opt.key.as_str();
                let value = match &opt.kind {
                    OptKind::Flag => ArgValue::Bool(matches.get_flag(key)),
                    OptKind::Bool => matches
                        .get_one::<bool>(key)
                        .map_or(ArgValue::Absent, |b| ArgValue::Bool(*b)),
                    OptKind::Int { .. } => matches
                        .get_one::<i64>(key)
                        .map_or(ArgValue::Absent, |n| ArgValue::Int(*n)),
                    OptKind::Strings { .. } | OptKind::Positional { many: true, .. } => strs(key),
                    OptKind::String { .. } | OptKind::Positional { .. } => matches
                        .get_one::<String>(key)
                        .map_or(ArgValue::Absent, |s| ArgValue::Str(s.clone())),
                };
                (opt.key.clone(), value)
            })
            .collect(),
    )
}
