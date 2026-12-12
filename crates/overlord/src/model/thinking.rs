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
    #[default]
    Auto,
}

impl ThinkingLevel {
    /// Every level, in the agent's order (`ConfiguredThinkingLevel`): `inherit` … `max`, then `auto`.
    pub const ALL: [ThinkingLevel; 9] = [
        ThinkingLevel::Inherit,
        ThinkingLevel::Off,
        ThinkingLevel::Minimal,
        ThinkingLevel::Low,
        ThinkingLevel::Medium,
        ThinkingLevel::High,
        ThinkingLevel::Xhigh,
        ThinkingLevel::Max,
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
            ThinkingLevel::Auto => "auto",
        }
    }

    /// `suffix` as a level: a level's name, `auto`, or a unique prefix of 2+ characters of a name (`hi`, `xh`, `med`);
    /// `None` otherwise (the suffix then belongs to the model id). `auto` is only ever whole.
    pub fn parse(suffix: &str) -> Option<ThinkingLevel> {
        if let Some(level) = Self::ALL.into_iter().find(|l| l.name() == suffix) {
            return Some(level);
        }
        if suffix.chars().count() < 2 {
            return None;
        }
        let mut matches = Self::ALL
            .into_iter()
            .filter(|l| *l != ThinkingLevel::Auto && l.name().starts_with(suffix));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suffix_is_a_name_auto_or_a_unique_prefix() {
        assert_eq!(ThinkingLevel::parse("high"), Some(ThinkingLevel::High));
        assert_eq!(ThinkingLevel::parse("auto"), Some(ThinkingLevel::Auto));
        assert_eq!(
            ThinkingLevel::parse("inherit"),
            Some(ThinkingLevel::Inherit)
        );
        assert_eq!(ThinkingLevel::parse("xh"), Some(ThinkingLevel::Xhigh));
        assert_eq!(ThinkingLevel::parse("med"), Some(ThinkingLevel::Medium));
        assert_eq!(ThinkingLevel::parse("mi"), Some(ThinkingLevel::Minimal));
        assert_eq!(ThinkingLevel::parse("m"), None, "one character");
        assert_eq!(ThinkingLevel::parse("au"), None, "auto is only whole");
        assert_eq!(ThinkingLevel::parse("latest"), None);
    }
}
