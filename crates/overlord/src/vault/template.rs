//! What the credential verbs take (spec sections 2 and 5): a grant's duration and reason, a provider's name, and the
//! templates `with_credentials` fills: text in which `{{op://…}}` or `{{bw://…}}` marks a value. An `env` or `file`
//! entry whose whole value is one ref may name it bare (`GH_TOKEN=op://Private/GitHub/token`).

use std::collections::{BTreeMap, BTreeSet};

use overlord_node_proto::vault::{GRANT_MAX_S, GRANT_MIN_S, Provider, RESOLVE_REFS_MAX};

/// The longest reason, in characters.
pub const REASON_MAX_CHARS: usize = 200;
/// What a refusal of a ref or a value in `command` says.
pub const COMMAND_REFUSAL: &str = "refs go in env, file or stdin, never in the command";

/// A grant's duration in seconds: `5m` to `360m` in minutes, or `1h` to `6h` in whole hours.
pub fn parse_duration(text: &str) -> Result<u32, String> {
    let text = text.trim();
    let refused = || {
        format!(
            "duration {text}: it is 5m to 360m in minutes, or 1h to 6h in whole hours, e.g. 15m or 2h"
        )
    };
    let (number, per) = if let Some(hours) = text.strip_suffix('h') {
        (hours, 3600)
    } else if let Some(minutes) = text.strip_suffix('m') {
        (minutes, 60)
    } else {
        return Err(refused());
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(refused());
    }
    number
        .parse::<u32>()
        .ok()
        .and_then(|n| n.checked_mul(per))
        .filter(|s| (GRANT_MIN_S..=GRANT_MAX_S).contains(s))
        .ok_or_else(refused)
}

/// A grant's reason: 1 to [`REASON_MAX_CHARS`] characters, not blank.
pub fn check_reason(reason: &str) -> Result<(), String> {
    let chars = reason.chars().count();
    if reason.trim().is_empty() || chars > REASON_MAX_CHARS {
        return Err(format!(
            "reason: 1 to {REASON_MAX_CHARS} characters saying why the grant is needed (this one has {chars})"
        ));
    }
    Ok(())
}

/// `1password` or `bitwarden`; none names either.
pub fn parse_provider(text: Option<&str>) -> Result<Option<Provider>, String> {
    text.map(|text| {
        Provider::parse(text)
            .ok_or_else(|| format!("provider {text}: it is 1password or bitwarden"))
    })
    .transpose()
}

/// One piece of a template.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Ref(String),
}

/// Text with refs in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    parts: Vec<Part>,
}

/// Whether `text` is one ref: `op://…` or `bw://…`, something after the scheme, no brace and no control character
/// (newline, tab). Spaces are in: vault, item and field names hold them (`op://Loup/AWS - Sherpas/one-time password`).
fn is_ref(text: &str) -> bool {
    Provider::of_ref(text).is_some()
        && !text["op://".len()..].trim().is_empty()
        && !text.contains(|c: char| c.is_control() || c == '{' || c == '}')
}

impl Template {
    /// `text` read as a template: each `{{<ref>}}` a value; any other `{{…}}` stays text.
    pub fn parse(text: &str) -> Result<Template, String> {
        let mut parts = Vec::new();
        let mut rest = text;
        let mut literal = String::new();
        while let Some((before, inner)) = rest.split_once("{{") {
            literal.push_str(before);
            let Some((candidate, after_close)) = inner.split_once("}}") else {
                if Provider::of_ref(inner.trim_start()).is_some() {
                    return Err(format!(
                        "a ref opened with {{{{ is never closed with }}}}: {}",
                        inner.chars().take(60).collect::<String>()
                    ));
                }
                literal.push_str("{{");
                literal.push_str(inner);
                rest = "";
                break;
            };
            let reference = candidate.trim();
            if Provider::of_ref(reference).is_some() {
                if !is_ref(reference) {
                    return Err(format!(
                        "{reference} is no ref: op://<vault>/<item>/<field> or bw://<item id>/<field>"
                    ));
                }
                if !literal.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut literal)));
                }
                parts.push(Part::Ref(reference.to_owned()));
            } else {
                literal.push_str("{{");
                literal.push_str(candidate);
                literal.push_str("}}");
            }
            rest = after_close;
        }
        literal.push_str(rest);
        if !literal.is_empty() {
            parts.push(Part::Text(literal));
        }
        Ok(Template { parts })
    }

    /// The template of an `env` or `file` entry's value: a bare ref as the whole value, else [`Template::parse`].
    pub fn of_value(value: &str) -> Result<Template, String> {
        if is_ref(value) {
            return Ok(Template {
                parts: vec![Part::Ref(value.to_owned())],
            });
        }
        Template::parse(value)
    }

    /// The refs it names, in order, repeats included.
    pub fn refs(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|part| match part {
            Part::Ref(r) => Some(r.as_str()),
            Part::Text(_) => None,
        })
    }

    /// The template with each ref replaced by its value's bytes in `values`; a ref with none stays empty (never
    /// happens: the node resolves each ref named or refuses).
    pub fn fill(&self, values: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        let mut filled = Vec::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => filled.extend_from_slice(text.as_bytes()),
                Part::Ref(r) => {
                    filled.extend_from_slice(values.get(r).map_or(&[][..], Vec::as_slice));
                }
            }
        }
        filled
    }
}

/// An `env` or `file` entry, `NAME=<template>`: its variable name and template. `kind` names the option in a refusal.
pub fn parse_entry(entry: &str, kind: &str) -> Result<(String, Template), String> {
    let Some((name, value)) = entry.split_once('=') else {
        return Err(format!(
            "{kind} {entry}: it is NAME=<template>, e.g. GH_TOKEN=op://Private/GitHub/token"
        ));
    };
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return Err(format!(
            "{kind} {name}: a variable name is letters, digits and _, not starting with a digit"
        ));
    }
    Ok((name.to_owned(), Template::of_value(value)?))
}

/// Every distinct ref of `templates`, in first-seen order: refused with none, past [`RESOLVE_REFS_MAX`], or with a ref
/// of another provider than `provider`.
pub fn refs_of<'t>(
    templates: impl IntoIterator<Item = &'t Template>,
    provider: Provider,
) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    let mut refs = Vec::new();
    for reference in templates.into_iter().flat_map(Template::refs) {
        if Provider::of_ref(reference) != Some(provider) {
            return Err(format!(
                "{reference} is not a {} ref, and the grant is of {}: its refs start {}",
                provider.as_str(),
                provider.as_str(),
                match provider {
                    Provider::OnePassword => "op://",
                    Provider::Bitwarden => "bw://",
                }
            ));
        }
        if seen.insert(reference) {
            refs.push(reference.to_owned());
        }
    }
    if refs.is_empty() {
        return Err(
            "no ref to fill: name one in env, file or stdin, as {{op://…}} or {{bw://…}} (or bare as an env or file entry's whole value)"
                .to_owned(),
        );
    }
    if refs.len() > RESOLVE_REFS_MAX {
        return Err(format!(
            "{} refs: one call fills at most {RESOLVE_REFS_MAX}",
            refs.len()
        ));
    }
    Ok(refs)
}

/// Whether `command` names a ref: what [`COMMAND_REFUSAL`] refuses, with a value the cleaner holds.
pub fn command_names_ref(command: &str) -> bool {
    command.contains("op://") || command.contains("bw://")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;

    use overlord_node_proto::vault::Provider;

    use super::{
        Template, check_reason, command_names_ref, parse_duration, parse_entry, parse_provider,
        refs_of,
    };

    #[test]
    fn a_duration_is_5m_to_360m_or_1h_to_6h() {
        assert_eq!(parse_duration("5m").unwrap(), 300);
        assert_eq!(parse_duration("15m").unwrap(), 900);
        assert_eq!(parse_duration("1h").unwrap(), 3600);
        assert_eq!(parse_duration("6h").unwrap(), 6 * 3600);
        assert_eq!(parse_duration("90m").unwrap(), 5400);
        assert_eq!(parse_duration("360m").unwrap(), 6 * 3600);
        for refused in [
            "7h", "0m", "4m", "0h", "361m", "1.5h", "h", "", "2", "2d", "-1h", "+2h",
        ] {
            assert!(parse_duration(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_reason_is_1_to_200_characters() {
        assert!(check_reason("deploy the site").is_ok());
        assert!(check_reason(&"é".repeat(200)).is_ok());
        assert!(check_reason(&"a".repeat(201)).is_err());
        assert!(check_reason("").is_err());
        assert!(check_reason("   ").is_err());
    }

    #[test]
    fn a_provider_is_1password_or_bitwarden() {
        assert_eq!(parse_provider(None).unwrap(), None);
        assert_eq!(
            parse_provider(Some("bitwarden")).unwrap(),
            Some(Provider::Bitwarden)
        );
        assert!(parse_provider(Some("lastpass")).is_err());
    }

    #[test]
    fn a_template_fills_each_marked_ref_and_keeps_other_braces() {
        let template =
            Template::parse("user={{ op://V/I/user }}&p={{op://V/I/pw}} {{name}}").unwrap();
        assert_eq!(
            template.refs().collect::<Vec<_>>(),
            ["op://V/I/user", "op://V/I/pw"]
        );
        let values = BTreeMap::from([
            ("op://V/I/user".to_owned(), b"bob".to_vec()),
            ("op://V/I/pw".to_owned(), vec![0x00, 0xff, 0x80]),
        ]);
        assert_eq!(
            template.fill(&values),
            b"user=bob&p=\x00\xff\x80 {{name}}",
            "a value's bytes go in as they are"
        );
        assert!(Template::parse("{{op://V/I/pw").is_err(), "an unclosed ref");
        assert!(Template::parse("{{op:// }}").is_err(), "an empty ref");
        assert_eq!(Template::parse("no ref {{ x").unwrap().refs().count(), 0);
    }

    #[test]
    fn a_ref_holds_spaces_in_its_vault_item_and_field_but_no_newline_or_brace() {
        let spaced = "op://Loup Shared/AWS - Sherpas - Loup/one-time password";
        let template = Template::parse(&format!("code={{{{ {spaced} }}}};")).unwrap();
        assert_eq!(template.refs().collect::<Vec<_>>(), [spaced]);
        let (_, bare) = parse_entry(&format!("OTP={spaced}"), "env").unwrap();
        assert_eq!(
            bare.refs().collect::<Vec<_>>(),
            [spaced],
            "a bare value is the whole ref"
        );
        let (_, by_id) = parse_entry("K=bw://bw-gh/api key", "file").unwrap();
        assert_eq!(by_id.refs().collect::<Vec<_>>(), ["bw://bw-gh/api key"]);
        assert!(Template::parse("{{op://V/I\n/f}}").is_err(), "a newline");
        assert!(Template::parse("{{op://V/I\t/f}}").is_err(), "a tab");
        assert!(Template::parse("{{op://V/{I}/f}}").is_err(), "a brace");
    }

    #[test]
    fn an_entry_takes_a_bare_ref_as_its_whole_value() {
        let (name, template) = parse_entry("GH_TOKEN=op://Private/GitHub/token", "env").unwrap();
        assert_eq!(name, "GH_TOKEN");
        assert_eq!(
            template.refs().collect::<Vec<_>>(),
            ["op://Private/GitHub/token"]
        );
        let (_, template) = parse_entry("URL=https://x/op://y", "env").unwrap();
        assert_eq!(
            template.refs().count(),
            0,
            "a ref inside text needs its braces"
        );
        assert!(parse_entry("1X=op://a/b/c", "env").is_err());
        assert!(parse_entry("NOEQUALS", "file").is_err());
    }

    #[test]
    fn refs_are_distinct_of_the_grant_s_provider_and_at_least_one() {
        let a = Template::of_value("op://V/I/a").unwrap();
        let b = Template::parse("{{op://V/I/a}}:{{op://V/I/b}}").unwrap();
        assert_eq!(
            refs_of([&a, &b], Provider::OnePassword).unwrap(),
            ["op://V/I/a", "op://V/I/b"]
        );
        assert!(refs_of([&a], Provider::Bitwarden).is_err());
        let none = Template::parse("plain").unwrap();
        assert!(refs_of([&none], Provider::OnePassword).is_err());
    }

    #[test]
    fn a_command_naming_a_ref_is_caught() {
        assert!(command_names_ref("curl -H \"$(op read op://V/I/pw)\""));
        assert!(command_names_ref("echo bw://abc/password"));
        assert!(!command_names_ref(
            "curl -H \"Authorization: Bearer $GH_TOKEN\""
        ));
    }
}
