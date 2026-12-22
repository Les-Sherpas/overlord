//! Thinking levels as a model selector's `:level` suffix names them, in the agent's order.

/// A thinking level as a `:level` suffix names it. `Inherit` is resolved by callers and never reaches a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThinkingLevel {
    Inherit,
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
    Persistent,
    #[default]
    Auto,
}

impl ThinkingLevel {
    /// Every configured OMP level, with `inherit` for an unset effort.
    pub const ALL: [ThinkingLevel; 10] = [
        ThinkingLevel::Inherit,
        ThinkingLevel::Off,
        ThinkingLevel::Minimal,
        ThinkingLevel::Low,
        ThinkingLevel::Medium,
        ThinkingLevel::High,
        ThinkingLevel::Xhigh,
        ThinkingLevel::Max,
        ThinkingLevel::Persistent,
        ThinkingLevel::Auto,
    ];

    /// The canonical name.
    pub const fn name(self) -> &'static str {
        match self {
            ThinkingLevel::Inherit => "inherit",
            ThinkingLevel::Off => "off",
            ThinkingLevel::Minimal => "minimal",
            ThinkingLevel::Low => "low",
            ThinkingLevel::Medium => "medium",
            ThinkingLevel::High => "high",
            ThinkingLevel::Xhigh => "xhigh",
            ThinkingLevel::Max => "max",
            ThinkingLevel::Persistent => "persistent",
            ThinkingLevel::Auto => "auto",
        }
    }

    /// `suffix` as a level: a level's name, `auto`, or a unique prefix of 2+ characters of a name (`hi`, `xh`, `med`);
    /// `None` otherwise (the suffix then belongs to the model id). `auto` and `persistent` are only ever whole.
    pub fn parse(suffix: &str) -> Option<ThinkingLevel> {
        if let Some(level) = Self::ALL.into_iter().find(|l| l.name() == suffix) {
            return Some(level);
        }
        if suffix.chars().count() < 2 {
            return None;
        }
        let mut matches = Self::ALL.into_iter().filter(|l| {
            !matches!(l, ThinkingLevel::Auto | ThinkingLevel::Persistent)
                && l.name().starts_with(suffix)
        });
        match (matches.next(), matches.next()) {
            (Some(level), None) => Some(level),
            _ => None,
        }
    }
}

impl std::fmt::Display for ThinkingLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
