//! Read access and bounded recovery for a pre-authorized Slack installation. Response types intentionally omit text.

use std::time::Duration;

use overlord_core::Env;
use overlord_core::http::HttpClient;
use serde::Deserialize;
use url::Url;

use super::{ChannelKind, Identity, Message, SlackTs, Target};

const API: &str = "https://slack.com/api/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BYTES: usize = 512 * 1024;
const MAX_PAGES: usize = 2;

pub(super) struct Web {
    client: HttpClient,
    authorization: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadError {
    Denied,
    Unsupported,
    Transient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CatchUp {
    Matched,
    Complete,
    Incomplete,
}

/// Separate API status from method-specific fields so errors cannot masquerade as empty successful history.
#[derive(Deserialize)]
struct Status<'a> {
    ok: bool,
    error: Option<&'a str>,
}

fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, ReadError> {
    let status: Status<'_> = serde_json::from_slice(bytes).map_err(|_| ReadError::Transient)?;
    if status.ok {
        serde_json::from_slice(bytes).map_err(|_| ReadError::Transient)
    } else {
        Err(match status.error {
            Some(
                "invalid_auth"
                | "not_authed"
                | "token_revoked"
                | "token_expired"
                | "account_inactive"
                | "access_denied"
                | "channel_not_found"
                | "not_in_channel"
                | "no_permission"
                | "channel_is_limited_access"
                | "team_access_not_granted"
                | "thread_not_found",
            ) => ReadError::Denied,
            Some(
                "missing_scope"
                | "not_allowed_token_type"
                | "method_not_supported_for_channel_type"
                | "method_deprecated"
                | "is_bot",
            ) => ReadError::Unsupported,
            _ => ReadError::Transient,
        })
    }
}

impl Web {
    pub(super) fn new(env: &Env, token: &str) -> Result<Self, ReadError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| ReadError::Transient)?;
        Ok(Self {
            client: HttpClient::of_client(client, env),
            authorization: format!("Bearer {token}"),
        })
    }

    async fn request<'a>(
        &self,
        http: &str,
        method: &str,
        args: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Vec<u8>, ReadError> {
        let mut url = Url::parse(API)
            .and_then(|base| base.join(method))
            .map_err(|_| ReadError::Transient)?;
        let mut args = args.into_iter().peekable();
        if args.peek().is_some() {
            url.query_pairs_mut().extend_pairs(args);
        }
        let response = self
            .client
            .bytes_within(
                http,
                url.as_str(),
                &[("authorization", &self.authorization)],
                None,
                Some(REQUEST_TIMEOUT),
                MAX_BYTES,
            )
            .await
            .map_err(|_| ReadError::Transient)?;
        match response.status {
            200..=299 => Ok(response.body),
            401 | 403 => Err(ReadError::Denied),
            _ => Err(ReadError::Transient),
        }
    }

    pub(super) async fn identify(&self) -> Result<Identity, ReadError> {
        #[derive(Deserialize)]
        struct Who {
            team_id: String,
            user_id: String,
            bot_id: Option<serde::de::IgnoredAny>,
            is_enterprise_install: Option<bool>,
        }
        let who: Who = decode(&self.request("POST", "auth.test", []).await?)?;
        if who.is_enterprise_install == Some(true) {
            return Err(ReadError::Unsupported);
        }
        Ok(Identity {
            team: who.team_id,
            user: who.user_id,
            bot: who.bot_id.is_some(),
        })
    }

    pub(super) async fn access(
        &self,
        target: &Target,
        identity: &Identity,
    ) -> Result<ChannelKind, ReadError> {
        let bytes = self
            .request(
                "GET",
                "conversations.info",
                [("channel", target.channel.as_str())],
            )
            .await?;
        conversation_access(&bytes, target, identity)
    }

    pub(super) async fn catch_up(
        &self,
        target: &Target,
        identity: &Identity,
        oldest: SlackTs,
        latest: SlackTs,
    ) -> Result<CatchUp, ReadError> {
        let oldest_arg = oldest.to_string();
        let latest_arg = latest.to_string();
        let root_arg = target.thread.map(|root| root.to_string());
        let method = if root_arg.is_some() {
            "conversations.replies"
        } else {
            "conversations.history"
        };
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let args = [
                Some(("channel", target.channel.as_str())),
                Some(("oldest", oldest_arg.as_str())),
                Some(("latest", latest_arg.as_str())),
                Some(("inclusive", "false")),
                Some(("limit", "15")),
                root_arg.as_deref().map(|root| ("ts", root)),
                cursor.as_deref().map(|cursor| ("cursor", cursor)),
            ];
            let response = self
                .request("GET", method, args.into_iter().flatten())
                .await?;
            match page(&response, target, identity, oldest, latest)? {
                Page::Matched => return Ok(CatchUp::Matched),
                Page::Complete => return Ok(CatchUp::Complete),
                Page::Incomplete => break,
                Page::More(next) => cursor = Some(next.to_owned()),
            }
        }
        Ok(CatchUp::Incomplete)
    }
}

#[derive(Deserialize)]
struct Conversation<'a> {
    id: &'a str,
    context_team_id: Option<&'a str>,
    user: Option<&'a str>,
    is_im: Option<bool>,
    is_mpim: Option<bool>,
    is_channel: Option<bool>,
    is_group: Option<bool>,
    is_private: Option<bool>,
    is_member: Option<bool>,
    is_archived: Option<bool>,
}

fn conversation_access(
    bytes: &[u8],
    target: &Target,
    identity: &Identity,
) -> Result<ChannelKind, ReadError> {
    #[derive(Deserialize)]
    struct Info<'a> {
        #[serde(borrow)]
        channel: Conversation<'a>,
    }
    let channel = decode::<Info<'_>>(bytes)?.channel;
    if channel.id != target.channel
        || identity.team != target.team
        || identity.user == target.sender
        || channel
            .context_team_id
            .is_some_and(|team| team != identity.team)
        || channel.is_archived == Some(true)
    {
        return Err(ReadError::Denied);
    }
    // Slack's authenticated conversations.info only returns an IM containing the caller. Require its documented
    // counterparty field as well, never infer DM access from the shape of the supplied channel id.
    if channel.is_im == Some(true) {
        return if channel.user == Some(target.sender.as_str()) {
            Ok(ChannelKind::Im)
        } else {
            Err(ReadError::Denied)
        };
    }
    if channel.is_member != Some(true) || target.thread.is_none() {
        return Err(ReadError::Denied);
    }
    if channel.is_mpim == Some(true) {
        Ok(ChannelKind::Mpim)
    } else if channel.is_group == Some(true)
        || channel.is_private == Some(true) && channel.is_channel == Some(true)
    {
        Ok(ChannelKind::Group)
    } else if channel.is_channel == Some(true) && channel.is_private == Some(false) {
        Ok(ChannelKind::Channel)
    } else {
        Err(ReadError::Unsupported)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Page<'a> {
    Matched,
    Complete,
    Incomplete,
    More(&'a str),
}

fn page<'a>(
    bytes: &'a [u8],
    target: &Target,
    identity: &Identity,
    oldest: SlackTs,
    latest: SlackTs,
) -> Result<Page<'a>, ReadError> {
    #[derive(Deserialize)]
    struct Metadata<'a> {
        next_cursor: Option<&'a str>,
    }
    #[derive(Deserialize)]
    struct History<'a> {
        #[serde(borrow)]
        messages: Vec<Message<'a>>,
        has_more: Option<bool>,
        #[serde(borrow)]
        response_metadata: Option<Metadata<'a>>,
    }
    let history: History<'_> = decode(bytes)?;
    if history.messages.iter().any(|message| {
        message
            .ts
            .and_then(SlackTs::parse)
            .is_some_and(|ts| ts > oldest && ts < latest)
            && message.matches(target, identity)
    }) {
        return Ok(Page::Matched);
    }
    if let Some(cursor) = history
        .response_metadata
        .and_then(|m| m.next_cursor)
        .filter(|c| !c.is_empty())
    {
        Ok(Page::More(cursor))
    } else if history.has_more == Some(true) {
        Ok(Page::Incomplete)
    } else {
        Ok(Page::Complete)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn identity(bot: bool) -> Identity {
        Identity {
            team: "TEXAMPLE".to_owned(),
            user: "ULISTENER".to_owned(),
            bot,
        }
    }

    #[test]
    fn metadata_for_an_unjoined_channel_or_another_dm_never_proves_access() {
        let channel =
            Target::parse("TEXAMPLE/CEXAMPLE/USENDER/1766000000.000002/1766000000.000001").unwrap();
        let dm = Target::parse("TEXAMPLE/DEXAMPLE/USENDER/1766000000.000002").unwrap();
        for (target, json) in [
            (&channel, br#"{"ok":true,"channel":{"id":"CEXAMPLE","is_channel":true,"is_private":false,"is_member":false}}"#.as_slice()),
            (&dm, br#"{"ok":true,"channel":{"id":"DEXAMPLE","is_im":true,"user":"UOTHER"}}"#.as_slice()),
            (&dm, br#"{"ok":false,"error":"channel_not_found"}"#.as_slice()),
        ] {
            assert_eq!(conversation_access(json, target, &identity(true)), Err(ReadError::Denied));
        }
        assert_eq!(
            conversation_access(
                br#"{"ok":true,"channel":{"id":"DEXAMPLE","is_im":true,"user":"USENDER"}}"#,
                &dm,
                &identity(false)
            ),
            Ok(ChannelKind::Im)
        );
    }

    #[test]
    fn catch_up_accepts_thread_parents_as_top_level_dm_messages() {
        let target = Target::parse("TEXAMPLE/DEXAMPLE/USENDER/1766000000.000002").unwrap();
        let latest = SlackTs::parse("1766000000.000006").unwrap();
        let parent = br#"{"ok":true,"messages":[
            {"type":"message","user":"USENDER","ts":"1766000000.000003","thread_ts":"1766000000.000003"}
        ]}"#;
        let child = br#"{"ok":true,"messages":[
            {"type":"message","user":"USENDER","ts":"1766000000.000004","thread_ts":"1766000000.000003"}
        ]}"#;
        assert_eq!(
            page(parent, &target, &identity(false), target.after, latest),
            Ok(Page::Matched)
        );
        assert_eq!(
            page(child, &target, &identity(false), target.after, latest),
            Ok(Page::Complete)
        );
    }

    #[test]
    fn catch_up_uses_original_message_timestamp_and_exact_thread_not_an_edit() {
        let target =
            Target::parse("TEXAMPLE/CEXAMPLE/USENDER/1766000000.000002/1766000000.000001").unwrap();
        let latest = SlackTs::parse("1766000000.000006").unwrap();
        let response = br#"{"ok":true,"messages":[
            {"type":"message","user":"USENDER","ts":"1766000000.000002","thread_ts":"1766000000.000001"},
            {"type":"message","user":"USENDER","ts":"1766000000.000003","thread_ts":"1766000000.000001","edited":{"ts":"1766000000.000005"}},
            {"type":"message","user":"USENDER","ts":"1766000000.000004","thread_ts":"1766000000.000003"},
            {"type":"message","user":"USENDER","ts":"1766000000.000006","thread_ts":"1766000000.000001"}
        ],"has_more":true,"response_metadata":{"next_cursor":"next"}}"#;
        assert_eq!(
            page(response, &target, &identity(false), target.after, latest),
            Ok(Page::More("next"))
        );
        assert_eq!(page(br#"{"ok":true,"messages":[{"type":"message","user":"USENDER","ts":"1766000000.000005","thread_ts":"1766000000.000001","text":"invented reply"}]}"#,
            &target, &identity(false), target.after, latest), Ok(Page::Matched));
        assert_eq!(
            page(
                br#"{"ok":false,"error":"missing_scope"}"#,
                &target,
                &identity(false),
                target.after,
                latest
            ),
            Err(ReadError::Unsupported)
        );
    }
}
