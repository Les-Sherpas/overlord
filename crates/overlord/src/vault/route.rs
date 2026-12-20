//! Which node a new grant or unlock window goes to (spec section 2, D3): the first online node advertising
//! `vault:<provider>` (a window: and `vault-unlock` and `authenticate:biometric`, since a node that opens windows only
//! from an SSH login never receives `unlock`), ordered by the workspace setting `vault.node-preference` (node names,
//! comma-separated; the names it lists first, in its order), then by node id. With no such node, the daemon setting
//! `vault.ssh-fallback` names where the user opens a window from their phone.

use overlord_core::Error;
use overlord_node_proto::vault::{Authenticate, CAPABILITY_UNLOCK, Provider};

use crate::node::link::LiveNode;

/// The workspace setting naming the nodes a grant goes to first.
pub const NODE_PREFERENCE_SETTING: &str = "vault.node-preference";

/// `vault.node-preference`'s names, in its order: comma-separated, blanks dropped.
pub fn preference_of(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The setting's check: node names, as `node list` names them.
pub fn check_preference(text: &str) -> Result<(), Error> {
    match preference_of(text).into_iter().find(|name| {
        !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    }) {
        Some(bad) => Err(Error::refused(format!(
            "{NODE_PREFERENCE_SETTING}: {bad} is no node name (lowercase letters, digits and -); expected names separated by commas, e.g. laptop,build"
        ))),
        None => Ok(()),
    }
}

/// The vault providers `node`'s last `load` advertises, in [`Provider::ALL`]'s order.
pub fn capable_of(node: &LiveNode) -> Vec<Provider> {
    let capabilities = node
        .load
        .as_ref()
        .map_or(&[][..], |load| load.capabilities.as_slice());
    Provider::ALL
        .into_iter()
        .filter(|p| capabilities.iter().any(|c| *c == p.capability()))
        .collect()
}

/// The nodes `live` in the order a vault call tries them: by `preference`, then by node id.
fn ordered<'a>(live: &'a [LiveNode], preference: &[String]) -> Vec<&'a LiveNode> {
    let mut ordered: Vec<&LiveNode> = live.iter().collect();
    ordered.sort_by(|a, b| {
        let rank = |n: &LiveNode| {
            preference
                .iter()
                .position(|name| *name == n.name)
                .unwrap_or(usize::MAX)
        };
        rank(a).cmp(&rank(b)).then_with(|| a.id.cmp(&b.id))
    });
    ordered
}

/// The node an `unlock` of `provider` goes to: among `live`, the online ones advertising `vault:<provider>`,
/// [`CAPABILITY_UNLOCK`] and `authenticate:biometric`, the first by `preference` then by node id. Refused `no_node`
/// naming every node and why it does not qualify; when `ssh_fallback` (the daemon setting `vault.ssh-fallback`, an
/// SSH destination) is set, the refusal ends with the command that opens a window from the user's phone.
pub fn choose_unlock_node(
    live: &[LiveNode],
    preference: &[String],
    provider: Provider,
    ssh_fallback: Option<&str>,
) -> Result<LiveNode, String> {
    let mut why = Vec::with_capacity(live.len());
    for node in ordered(live, preference) {
        let capabilities = node
            .load
            .as_ref()
            .map_or(&[][..], |load| load.capabilities.as_slice());
        let has = |capability: &str| capabilities.iter().any(|c| c == capability);
        let missing = if !node.online {
            Some("offline".to_owned())
        } else if !has(&provider.capability()) {
            Some(format!("no {}", provider.capability()))
        } else if !has(CAPABILITY_UNLOCK) {
            Some(format!("no {CAPABILITY_UNLOCK} (an older node)"))
        } else if !has(&Authenticate::Biometric.capability()) {
            Some("opens windows only from an SSH login".to_owned())
        } else {
            None
        };
        match missing {
            None => return Ok(node.clone()),
            Some(missing) => why.push(format!("{}: {missing}", node.name)),
        }
    }
    let nodes = if why.is_empty() {
        "no node is enrolled".to_owned()
    } else {
        why.join(", ")
    };
    let mut refusal = format!(
        "no_node: no node can open a {} window by itself ({nodes})",
        provider.as_str()
    );
    if let Some(destination) = ssh_fallback.map(str::trim).filter(|d| !d.is_empty()) {
        refusal.push_str("; open a window from your phone: ssh ");
        refusal.push_str(destination);
    }
    Err(refusal)
}

/// The problem with a `vault.ssh-fallback` value, if any: an SSH destination `user@host`, no space, no option.
pub fn ssh_fallback_problem(text: &str) -> Option<String> {
    let shaped = text
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty() && !host.contains('@'))
        && !text.starts_with('-')
        && !text.contains(|c: char| c.is_whitespace() || c.is_control());
    (!shaped).then(|| {
        format!(
            "{SSH_FALLBACK_SETTING} is an SSH destination such as overlord-vault@mac.tailnet, not {}",
            overlord_core::json::repr(text)
        )
    })
}

/// The daemon setting naming the SSH destination that opens a window from the user's phone (`user@host`).
pub const SSH_FALLBACK_SETTING: &str = "vault.ssh-fallback";

/// The node a grant of `provider` (none: either) goes to, and the provider it grants: among `live`, the online ones
/// advertising it, the first by `preference` then by node id; with no provider named, that node's first in
/// [`Provider::ALL`]. Refused naming every node and why it does not qualify, or that no node is enrolled.
pub fn choose_node(
    live: &[LiveNode],
    preference: &[String],
    provider: Option<Provider>,
) -> Result<(LiveNode, Provider), String> {
    if live.is_empty() {
        return Err(
            "no node is enrolled: a vault grant is held by a node (`node enroll`)".to_owned(),
        );
    }
    let ordered = ordered(live, preference);
    let mut why = Vec::with_capacity(ordered.len());
    for node in ordered {
        if !node.online {
            why.push(format!("{}: offline", node.name));
            continue;
        }
        let capable = capable_of(node);
        let chosen = match provider {
            Some(p) => capable.contains(&p).then_some(p),
            None => capable.first().copied(),
        };
        match chosen {
            Some(p) => return Ok((node.clone(), p)),
            None => why.push(format!(
                "{}: no {}",
                node.name,
                provider.map_or_else(|| "vault capability".to_owned(), Provider::capability)
            )),
        }
    }
    Err(format!(
        "no node can grant {}: {}",
        provider.map_or("a vault", Provider::as_str),
        why.join(", ")
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_node_proto::vault::Provider;
    use overlord_node_proto::{LoadBody, NodeId};

    use super::{
        check_preference, choose_node, choose_unlock_node, preference_of, ssh_fallback_problem,
    };
    use crate::node::link::LiveNode;

    fn node(id: &str, name: &str, online: bool, capabilities: &[&str]) -> LiveNode {
        LiveNode {
            on_central_release: true,
            id: NodeId(id.to_owned()),
            name: name.to_owned(),
            online,
            hello: None,
            load: Some(LoadBody {
                upgrade: None,
                sessions: Vec::new(),
                load_average: 0.0,
                memory_free_bytes: 0,
                disk_free_bytes: 0,
                queue_len: 0,
                capabilities: capabilities.iter().map(|c| (*c).to_owned()).collect(),
                grants: Vec::new(),
                windows: Vec::new(),
                peers: Vec::new(),
                exec_mode: None,
            }),
            load_ts: Some(1.0),
        }
    }

    fn chosen(
        live: &[LiveNode],
        preference: &[&str],
        provider: Option<Provider>,
    ) -> (String, Provider) {
        let preference: Vec<String> = preference.iter().map(|p| (*p).to_owned()).collect();
        let (node, provider) = choose_node(live, &preference, provider).unwrap();
        (node.name, provider)
    }

    #[test]
    fn the_preference_goes_first_in_its_own_order() {
        let live = [
            node("n1", "alpha", true, &["vault:1password"]),
            node("n2", "beta", true, &["vault:1password"]),
            node("n3", "gamma", true, &["vault:1password"]),
        ];
        assert_eq!(chosen(&live, &["gamma", "beta"], None).0, "gamma");
        assert_eq!(chosen(&live, &["zeta", "beta"], None).0, "beta");
    }

    #[test]
    fn offline_and_incapable_nodes_are_passed_over() {
        let live = [
            node("n1", "alpha", false, &["vault:bitwarden"]),
            node("n2", "beta", true, &["vault:1password"]),
            node("n3", "gamma", true, &["vault:bitwarden"]),
        ];
        assert_eq!(
            chosen(&live, &["alpha"], Some(Provider::Bitwarden)),
            ("gamma".to_owned(), Provider::Bitwarden)
        );
    }

    #[test]
    fn the_refusal_names_each_node_and_why() {
        let live = [
            node("n1", "laptop", false, &["vault:1password"]),
            node("n2", "build", true, &["vault:bitwarden"]),
        ];
        let refused = choose_node(&live, &[], Some(Provider::OnePassword)).unwrap_err();
        assert_eq!(
            refused,
            "no node can grant 1password: laptop: offline, build: no vault:1password"
        );
        let refused = choose_node(&[node("n2", "build", true, &[])], &[], None).unwrap_err();
        assert_eq!(
            refused,
            "no node can grant a vault: build: no vault capability"
        );
        let refused = choose_node(&[], &[], None).unwrap_err();
        assert!(refused.starts_with("no node is enrolled"), "{refused}");
    }

    #[test]
    fn an_unlock_goes_to_a_biometric_node_before_an_ssh_one_whatever_the_preference() {
        let full = ["vault:1password", "vault-unlock", "authenticate:biometric"];
        let live = [
            node(
                "n1",
                "mini",
                true,
                &["vault:1password", "vault-unlock", "authenticate:ssh"],
            ),
            node("n2", "laptop", true, &full),
        ];
        let chosen =
            choose_unlock_node(&live, &["mini".to_owned()], Provider::OnePassword, None).unwrap();
        assert_eq!(chosen.name, "laptop");
        let both = [
            node("n1", "alpha", true, &full),
            node("n2", "beta", true, &full),
        ];
        let chosen =
            choose_unlock_node(&both, &["beta".to_owned()], Provider::OnePassword, None).unwrap();
        assert_eq!(
            chosen.name, "beta",
            "the preference orders the biometric ones"
        );
    }

    #[test]
    fn no_unlock_node_names_each_node_and_the_ssh_command_when_one_is_set() {
        let live = [
            node(
                "n1",
                "mini",
                true,
                &["vault:1password", "vault-unlock", "authenticate:ssh"],
            ),
            node("n2", "old", true, &["vault:1password"]),
            node(
                "n3",
                "away",
                false,
                &["vault:1password", "vault-unlock", "authenticate:biometric"],
            ),
        ];
        let refused = choose_unlock_node(
            &live,
            &[],
            Provider::OnePassword,
            Some("overlord-vault@mini.tailnet"),
        )
        .unwrap_err();
        assert_eq!(
            refused,
            "no_node: no node can open a 1password window by itself (mini: opens windows only from an SSH login, \
             old: no vault-unlock (an older node), away: offline); open a window from your phone: ssh \
             overlord-vault@mini.tailnet"
        );
        let refused = choose_unlock_node(&live, &[], Provider::Bitwarden, None).unwrap_err();
        assert!(refused.starts_with("no_node: "), "{refused}");
        assert!(!refused.contains("ssh "), "no fallback set: {refused}");
        assert!(ssh_fallback_problem("overlord-vault@mini.tailnet").is_none());
        for bad in ["mini", "-oProxyCommand=x@y", "a b@c", "@host", "user@"] {
            assert!(ssh_fallback_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_preference_setting_reads_comma_separated_node_names() {
        assert_eq!(preference_of(" laptop, ,build "), ["laptop", "build"]);
        assert!(check_preference("laptop,build-2").is_ok());
        assert!(check_preference("").is_ok());
        assert!(check_preference("Laptop").is_err());
    }
}
