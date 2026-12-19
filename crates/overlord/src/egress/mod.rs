//! The egress proxy: how a lens (its frame and its refresh script) and a plugin call an external HTTPS API. The frame
//! has no network of its own (the lens CSP, the plugin CSP): it asks overlordd, which makes the request
//! ([`proxy::fetch`]), counts it per owner and host ([`store`]), and injects a secret the owner names by reference
//! ([`secret`]) once the user approved that owner sending that secret to that host. The secret's value never leaves
//! overlordd: not to the frame, the lens, a log, the API or a transcript; an answer that echoes it has it masked.
//!
//! Any public `https://` host is allowed until the user revokes it for that owner; loopback and private addresses are
//! refused ([`request::host_problem`], and the resolver of [`proxy::Egress`]'s client for names that resolve there).

pub mod proxy;
pub mod request;
pub mod secret;
pub mod store;

pub use proxy::{Egress, fetch};
pub use request::{EgressFetchAnswer, EgressFetchBody, EgressSecretUse};

/// Who calls out: a lens or a plugin, in one workspace. Its stored form is `lens:<id>` or `plugin:<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Owner {
    Lens(String),
    Plugin(String),
}

impl Owner {
    /// `lens:<id>` or `plugin:<id>`, or why `text` is neither.
    pub fn parse(text: &str) -> Result<Owner, overlord_core::Error> {
        let parsed = match text.split_once(':') {
            Some(("lens", id)) if !id.is_empty() => Owner::Lens(id.to_owned()),
            Some(("plugin", id)) if !id.is_empty() => Owner::Plugin(id.to_owned()),
            _ => {
                return Err(overlord_core::Error::refused(format!(
                    "owner `{text}` is neither `lens:<id>` nor `plugin:<id>`"
                )));
            }
        };
        Ok(parsed)
    }

    /// The stored form: `lens:<id>` or `plugin:<id>`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind(), self.id())
    }

    /// `lens` or `plugin`: the approval card's requester kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Owner::Lens(_) => "lens",
            Owner::Plugin(_) => "plugin",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Owner::Lens(id) | Owner::Plugin(id) => id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Owner;

    #[test]
    fn an_owner_reads_back_from_its_key_and_anything_else_is_refused() {
        for owner in [Owner::Lens("weather".into()), Owner::Plugin("acme".into())] {
            assert_eq!(Owner::parse(&owner.key()).ok(), Some(owner));
        }
        for bad in ["weather", "lens:", "session:Ann", ""] {
            assert!(Owner::parse(bad).is_err(), "{bad}");
        }
    }
}
