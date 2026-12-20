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
    fn the_preference_setting_reads_comma_separated_node_names() {
        assert_eq!(preference_of(" laptop, ,build "), ["laptop", "build"]);
        assert!(check_preference("laptop,build-2").is_ok());
        assert!(check_preference("").is_ok());
        assert!(check_preference("Laptop").is_err());
    }
}
