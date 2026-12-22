//! `question ask` (tool `question`) and `question withdraw` (tool `question_withdraw`): the one way a session asks the
//! user anything ([`crate::lenses::questions`]). The caller gives a template and its fields, never HTML; the question is
//! kept as an ask the Questions panel shows ([`store::set_question`]). The workspace's main session, or a session holding
//! an open ticket, proven, asks; the user's answer reaches it as `[ask <id>]`.

use overlord_core::Error;
use overlord_core::json::js_trim;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::caller::{Gate, require_session};
use crate::lenses::questions::{
    Question, QuestionDecision, QuestionInput, QuestionKind, QuestionOption, attachment_of,
};
use crate::lenses::store;
use crate::store::asks::{raise_handoff_question, withdraw_question};

const GATE: Gate = Gate {
    does: "asks the user",
    instead: "only a ticket's session or the main session asks the user",
};

/// An option as `question` takes it: `id: label`, then optionally ` — why` (or ` -- why`).
fn option_of(text: &str, at: &str) -> Result<QuestionOption, Error> {
    let Some((id, rest)) = text.split_once(':') else {
        return Err(Error::refused(format!(
            "{at}option `{text}` names no id: write it `id: Label — why`"
        )));
    };
    let (label, why) = match rest.split_once(" — ").or_else(|| rest.split_once(" -- ")) {
        Some((label, why)) => (label, Some(js_trim(why).to_owned())),
        None => (rest, None),
    };
    Ok(QuestionOption {
        id: js_trim(id).to_owned(),
        label: js_trim(label).to_owned(),
        why: why.filter(|w| !w.is_empty()),
    })
}

fn options_of(texts: &[String], at: &str) -> Result<Vec<QuestionOption>, Error> {
    texts.iter().map(|t| option_of(t, at)).collect()
}

/// A decision of a `multi` question as `decisions` gives it, its options in `option_of`'s words.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionArg {
    id: String,
    title: String,
    options: Vec<String>,
    recommended: String,
}

fn decisions_of(value: &Value) -> Result<Vec<QuestionDecision>, Error> {
    let args: Vec<DecisionArg> = serde_json::from_value(value.clone()).map_err(|e| {
        Error::refused(format!(
            "`decisions` is a list of {{id, title, options: [\"id: Label — why\", …], recommended}}: {e}"
        ))
    })?;
    args.into_iter()
        .enumerate()
        .map(|(n, d)| {
            Ok(QuestionDecision {
                options: options_of(&d.options, &format!("decision {} ", n + 1))?,
                id: d.id,
                title: d.title,
                recommended: d.recommended,
            })
        })
        .collect()
}

/// The question a call describes; refused naming the missing field or what does not fit its template.
fn question_of(ctx: &Ctx) -> Result<Question, Error> {
    let template = ctx.required("template")?;
    let need = |name: &str| -> Result<String, Error> {
        ctx.args
            .str(name)
            .map(str::to_owned)
            .ok_or_else(|| Error::refused(format!("template `{template}` needs `{name}`")))
    };
    let list = |name: &str| {
        ctx.args
            .strs(name)
            .map_or_else(Vec::new, <[String]>::to_vec)
    };
    let kind = match template {
        "go" => QuestionKind::Go {
            sets_going: need("sets_going")?,
            reversal: need("reversal")?,
        },
        "choice" => QuestionKind::Choice {
            options: options_of(&list("options"), "")?,
            recommended: need("recommended")?,
        },
        "multi" => {
            let text = need("decisions")?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| Error::refused(format!("`decisions` is no JSON list: {e}")))?;
            QuestionKind::Multi {
                decisions: decisions_of(&value)?,
            }
        }
        "value" => QuestionKind::Value {
            label: need("label")?,
            input: QuestionInput::parse(ctx.args.str("input").unwrap_or("text"))?,
            default: ctx.args.str("default").map(str::to_owned),
        },
        "draft" => QuestionKind::Draft {
            to: need("to")?,
            text: need("text")?,
            attachments: list("attachments")
                .iter()
                .map(|a| attachment_of(a))
                .collect(),
        },
        "done" => QuestionKind::Done {
            command: need("command")?,
        },
        other => {
            return Err(Error::refused(format!(
                "no question template `{other}`: go, choice, multi, value, draft or done"
            )));
        }
    };
    Question {
        id: ctx.required("id")?.to_owned(),
        title: ctx.required("title")?.to_owned(),
        context: list("context"),
        recommendation: ctx.args.str("recommendation").map(str::to_owned),
        kind,
    }
    .checked()
}

async fn question_ask(mut ctx: Ctx) -> Result<Output, Error> {
    let question = question_of(&ctx)?;
    let urgent = ctx.args.str("urgent").map(str::to_owned);
    let for_ticket = ctx.args.str("for_ticket").map(str::to_owned);
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    let db = k.db();
    let row = if let Some(ticket) = for_ticket.as_deref() {
        raise_handoff_question(
            &db,
            &k.key,
            &session,
            &question,
            urgent.as_deref(),
            ticket,
            now,
        )?
    } else {
        store::set_question(&db, &k.key, &session, &question, urgent.as_deref(), now)?
    };
    Ok(Output::Json(json!({
        "id": question.id,
        "ask": row,
        "note": format!(
            "Shown to the user in their Questions panel. Their answer arrives as a message opening [ask {}]; do not wait for it in this turn. Asking `{}` again revises this card.",
            question.id, question.id
        ),
    })))
}

async fn question_withdraw(mut ctx: Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?.to_owned();
    let now = ctx.now;
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    if !withdraw_question(&k.db(), &session, &id, now)? {
        return Err(Error::refused(format!(
            "you have no open question `{id}`: `ask_list` lists yours"
        )));
    }
    Ok(Output::Json(json!({ "withdrawn": id })))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("question ask", Handler::async_fn(question_ask))?;
    registry.set("question withdraw", Handler::async_fn(question_withdraw))?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_option_is_an_id_a_label_and_an_optional_why() {
        let o = option_of("ship: Ship now — the fastest path", "").unwrap();
        assert_eq!(
            (o.id.as_str(), o.label.as_str(), o.why.as_deref()),
            ("ship", "Ship now", Some("the fastest path"))
        );
        let o = option_of("wait: Wait -- QA first", "").unwrap();
        assert_eq!(
            (o.label.as_str(), o.why.as_deref()),
            ("Wait", Some("QA first"))
        );
        assert_eq!(option_of("later: Later", "").unwrap().why, None);
        assert!(
            option_of("no id here", "")
                .unwrap_err()
                .message()
                .contains("names no id")
        );
    }
}
