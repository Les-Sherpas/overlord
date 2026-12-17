//! The vocabulary and the role titles (TS's `roleTitle`): every word of overlord a
//! human or a session reads, by id, each term's singular and plural, and a workspace's stored `vocab.<id>` settings
//! overriding single terms on top of them. CLI verbs, db columns, slugs, cron ids, mail tags and home labels never
//! read this: they stay stable whatever the words.
//!
//! The reduced product dropped the terms of what it dropped: `janitor` and `sweep`, the dispatch roles
//! (`role.{builder,debugger,coordinator,researcher}[.short]`), the 22 pipeline steps and the ticket machine's
//! `state.ticket.{queued,assigned,blocked,paused}`. A light ticket is open or closed; `done` stays the
//! closed ticket's display word, and `group.*` stay for the panel's lanes. A stored `vocab.<dropped term>`
//! row is ignored, as any unknown term is.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::template::{TemplateValue, Values};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde::ser::SerializeMap as _;
use serde::{Serialize, Serializer};

use crate::config::panel::PanelLanguage;
use crate::store::stored::stored_with_prefix;

macro_rules! terms {
    ($($variant:ident => $id:literal = $default:literal / $french:literal,)*) => {
        /// A term's id (`TERM_IDS`), in its order.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum TermId {
            $($variant,)*
        }

        impl TermId {
            /// Every term, in `TERM_IDS` order.
            pub const ALL: &[TermId] = &[$(TermId::$variant,)*];

            /// Its id: `ticket`, `state.ticket.open`.
            pub const fn id(self) -> &'static str {
                match self {
                    $(TermId::$variant => $id,)*
                }
            }

            /// Its default words, as `vocab.<id>` stores them: `one` or `one|many`.
            pub const fn default_text(self) -> &'static str {
                match self {
                    $(TermId::$variant => $default,)*
                }
            }

            /// Its default words in the panel's `language`: the prompts always read [`TermId::default_text`].
            pub const fn panel_default_text(self, language: PanelLanguage) -> &'static str {
                match language {
                    PanelLanguage::En => self.default_text(),
                    PanelLanguage::Fr => match self {
                        $(TermId::$variant => $french,)*
                    },
                }
            }
        }
    };
}

terms! {
    Workspace => "workspace" = "workspace" / "espace de travail|espaces de travail",
    MainSession => "main-session" = "main session|main sessions" / "session principale|sessions principales",
    Session => "session" = "session|sessions" / "session|sessions",
    Ticket => "ticket" = "task" / "tâche|tâches",
    Todo => "todo" = "todo" / "action|actions",
    Scout => "scout" = "scout" / "éclaireur|éclaireurs",
    Documentalist => "documentalist" = "documentalist|documentalists" / "documentaliste|documentalistes",
    Reviewer => "reviewer" = "reviewer" / "relecteur|relecteurs",
    Orchestrator => "orchestrator" = "orchestrator" / "orchestrateur|orchestrateurs",
    Supervisor => "supervisor" = "supervisor" / "superviseur|superviseurs",
    Pin => "pin" = "pin" / "épingle|épingles",
    Pinned => "pinned" = "pinned|pinned" / "épinglé|épinglés",
    SpecialRoles => "special-roles" = "role & job|roles & jobs" / "rôle & job|rôles & jobs",
    Idle => "idle" = "idle|idle" / "inactive|inactives",
    Scan => "scan" = "scan" / "analyse|analyses",
    Pass => "pass" = "pass|passes" / "passage|passages",
    StateTicketOpen => "state.ticket.open" = "open|open" / "ouverte|ouvertes",
    StateTicketDone => "state.ticket.done" = "done|done" / "terminée|terminées",
    StateLiveWorking => "state.live.working" = "working|working" / "au travail|au travail",
    StateLiveIdle => "state.live.idle" = "idle|idle" / "inactive|inactives",
    StateLiveGone => "state.live.gone" = "gone|gone" / "partie|parties",
    StateLiveBetween => "state.live.between" = "waiting|waiting" / "en attente|en attente",
    StateTodoNew => "state.todo.new" = "not started|not started" / "pas commencée|pas commencées",
    StateTodoPostponed => "state.todo.postponed" = "postponed|postponed" / "reportée|reportées",
    StateTodoInProgress => "state.todo.in_progress" = "in progress|in progress" / "en cours|en cours",
    StateTodoDelegating => "state.todo.delegating" = "delegating|delegating" / "déléguée|déléguées",
    StateTodoDone => "state.todo.done" = "done|done" / "faite|faites",
    StateTodoStale => "state.todo.stale" = "stale|stale" / "périmée|périmées",
    StateTodoAsk => "state.todo.ask" = "ask|ask" / "question|questions",
    StateTodoError => "state.todo.error" = "error|error" / "erreur|erreurs",
    StateTodoCancelled => "state.todo.cancelled" = "cancelled|cancelled" / "annulée|annulées",
    StateTodoNoise => "state.todo.noise" = "noise|noise" / "bruit|bruit",
    MenuTodoDone => "menu.todo.done" = "Done|Done" / "Faite|Faites",
    MenuTodoStale => "menu.todo.stale" = "Stale|Stale" / "Périmée|Périmées",
    MenuTodoCancelled => "menu.todo.cancelled" = "Cancelled|Cancelled" / "Annulée|Annulées",
    MenuTodoNoise => "menu.todo.noise" = "Noise|Noise" / "Bruit|Bruit",
    MenuTodoInProgress => "menu.todo.in_progress" = "In progress|In progress" / "En cours|En cours",
    MenuTodoDelegating => "menu.todo.delegating" = "Delegated|Delegated" / "Déléguée|Déléguées",
    MenuTodoAsk => "menu.todo.ask" = "Needs an answer|Needs an answer" / "Attend une réponse|Attendent une réponse",
    MenuTodoError => "menu.todo.error" = "Error|Error" / "Erreur|Erreurs",
    AlertStalled => "alert.stalled" = "stalled on|stalled on" / "à l'arrêt sur|à l'arrêt sur",
    AlertStuck => "alert.stuck" = "stuck on|stuck on" / "bloquée sur|bloquées sur",
    AlertPaneGone => "alert.pane-gone" = "pane gone|pane gone" / "volet disparu|volets disparus",
    AlertNoTurn => "alert.no-turn" = "never started|never started" / "jamais démarrée|jamais démarrées",
    NowAsking => "now.asking" = "waiting on you|waiting on you" / "vous attend|vous attendent",
    WhenToday => "when.today" = "today|today" / "aujourd'hui|aujourd'hui",
    WhenYesterday => "when.yesterday" = "yesterday|yesterday" / "hier|hier",
    WhenWeek => "when.week" = "last week|last week" / "la semaine dernière|la semaine dernière",
    WhenMonth => "when.month" = "last month|last month" / "le mois dernier|le mois dernier",
    WhenQuarter => "when.quarter" = "last quarter|last quarter" / "le trimestre dernier|le trimestre dernier",
    WhenYear => "when.year" = "last year|last year" / "l'année dernière|l'année dernière",
    WhenOlder => "when.older" = "older|older" / "plus ancien|plus anciens",
    GroupWorking => "group.working" = "working|working" / "en cours|en cours",
    GroupReview => "group.review" = "in review|in review" / "en relecture|en relecture",
    GroupMerging => "group.merging" = "merging|merging" / "en fusion|en fusion",
    GroupShipping => "group.shipping" = "shipping|shipping" / "en livraison|en livraison",
    GroupLive => "group.live" = "live|live" / "en production|en production",
    GroupIdle => "group.idle" = "idle|idle" / "inactive|inactives",
    TimeIn => "time.in" = "in|in" / "dans|dans",
    TimeNow => "time.now" = "now|now" / "maintenant|maintenant",
}

impl TermId {
    /// The term `id` names, or none for an id the table does not know (a dropped one included).
    pub fn parse(id: &str) -> Option<TermId> {
        TermId::ALL.iter().copied().find(|t| t.id() == id)
    }
}

impl Serialize for TermId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

/// One term: what one of it is called, and what several are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Term {
    pub one: String,
    pub many: String,
}

impl Term {
    /// `one` or `one|many`; a bare word's plural is the word and an `s`.
    pub fn parse(text: &str) -> Term {
        let mut parts = text.split('|').map(str::trim);
        let one = parts.next().unwrap_or("").to_owned();
        let many = parts
            .next()
            .filter(|m| !m.is_empty())
            .map_or_else(|| format!("{one}s"), str::to_owned);
        Term { one, many }
    }

    /// The stored spelling: `one`, or `one|many` when the plural is not the word and an `s`.
    pub fn text(&self) -> String {
        if self.many == format!("{}s", self.one) {
            self.one.clone()
        } else {
            format!("{}|{}", self.one, self.many)
        }
    }
}

/// A workspace's words: every term, the defaults with its overrides over them, and the user's name (`user.name`), the
/// one word the prompts say that names a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vocabulary {
    terms: BTreeMap<TermId, Term>,
    user: Option<String>,
}

impl Default for Vocabulary {
    /// The default words, no user's name.
    fn default() -> Vocabulary {
        Vocabulary::with(&BTreeMap::new())
    }
}

impl Vocabulary {
    /// The default words, each override's term in place of the default's; no user's name.
    pub fn with(overrides: &BTreeMap<TermId, Term>) -> Vocabulary {
        Vocabulary::in_language(overrides, PanelLanguage::En)
    }

    /// The panel's default words in `language`, each override's term in place of the default's; no user's name.
    pub fn in_language(overrides: &BTreeMap<TermId, Term>, language: PanelLanguage) -> Vocabulary {
        Vocabulary {
            terms: TermId::ALL
                .iter()
                .map(|&id| {
                    let term = overrides
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| Term::parse(id.panel_default_text(language)));
                    (id, term)
                })
                .collect(),
            user: None,
        }
    }

    /// These words with the user's name, none while the user has not given it.
    #[must_use]
    pub fn with_user(mut self, name: Option<String>) -> Vocabulary {
        self.user = name;
        self
    }

    /// The user's name, none while unknown.
    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// One term.
    pub fn term(&self, id: TermId) -> Term {
        self.terms
            .get(&id)
            .cloned()
            .unwrap_or_else(|| Term::parse(id.default_text()))
    }
}

impl Serialize for Vocabulary {
    /// `{id: {one, many}}` in `TERM_IDS` order, as the TS `Vocabulary` record prints.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.terms.len()))?;
        for (id, term) in &self.terms {
            map.serialize_entry(id.id(), term)?;
        }
        map.end()
    }
}

/// `title`: each word's first letter up; `sentence`: the first letter only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordCase {
    Title,
    Sentence,
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn recase(text: &str, how: Option<WordCase>) -> String {
    match how {
        None => text.to_owned(),
        Some(WordCase::Sentence) => upper_first(text),
        Some(WordCase::Title) => {
            // `/(^|\s)(\p{Ll})/gu`: a lowercase letter at the start or after whitespace goes up.
            let mut out = String::with_capacity(text.len());
            let mut boundary = true;
            for ch in text.chars() {
                if boundary && ch.is_lowercase() {
                    out.extend(ch.to_uppercase());
                } else {
                    out.push(ch);
                }
                boundary = ch.is_whitespace();
            }
            out
        }
    }
}

/// How [`word`] says a term: its plural with `many`, in `case`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Say {
    pub many: bool,
    pub case: Option<WordCase>,
}

impl Say {
    pub const ONE: Say = Say {
        many: false,
        case: None,
    };
    pub const MANY: Say = Say {
        many: true,
        case: None,
    };

    pub const fn case(case: WordCase) -> Say {
        Say {
            many: false,
            case: Some(case),
        }
    }

    pub const fn many_case(case: WordCase) -> Say {
        Say {
            many: true,
            case: Some(case),
        }
    }
}

/// One term as text: its singular, or its plural, as stored or recased.
pub fn word(v: &Vocabulary, id: TermId, say: Say) -> String {
    let term = v.term(id);
    recase(if say.many { &term.many } else { &term.one }, say.case)
}

/// One of a term with its indefinite article: `a session`, `A session` with `sentence`. The article is read off the
/// first letter, so a word whose sound disagrees with its spelling (`an hour`) reads wrong.
pub fn a_word(v: &Vocabulary, id: TermId, sentence: bool) -> String {
    let one = word(v, id, Say::ONE);
    let vowel = one
        .chars()
        .next()
        .is_some_and(|c| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u'));
    let article = match (vowel, sentence) {
        (true, true) => "An",
        (true, false) => "an",
        (false, true) => "A",
        (false, false) => "a",
    };
    format!("{article} {one}")
}

/// A display state's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    Ticket,
    Live,
}

impl StateKind {
    const fn name(self) -> &'static str {
        match self {
            StateKind::Ticket => "ticket",
            StateKind::Live => "live",
        }
    }
}

/// A display state's term: `state.ticket.open`; none for a state the table does not know.
pub fn state_term(kind: StateKind, state: &str) -> Option<TermId> {
    TermId::parse(&format!("state.{}.{state}", kind.name()))
}

/// A state as the vocabulary says it, or the state itself when it has no term.
pub fn state_word(v: &Vocabulary, kind: StateKind, state: &str, case: Option<WordCase>) -> String {
    state_term(kind, state).map_or_else(
        || state.to_owned(),
        |id| word(v, id, Say { many: false, case }),
    )
}

/// A profile's title in the workspace's words: `The Reviewer`. No reader calls it yet; its test holds the wording.
#[cfg(test)]
pub fn profile_title(v: &Vocabulary, profile: crate::profile::Profile) -> String {
    format!(
        "The {}",
        word(v, profile.term(), Say::case(WordCase::Title))
    )
}

/// A brief template's term placeholders: `t_session` the singular, `t_session_many` the plural, `T_session` and
/// `T_session_many` with a capital first, `a_session` and `A_session` with the article; an id's `.` and `-` become `_`
/// (`t_special_roles_many`).
pub fn brief_terms(v: &Vocabulary) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for &id in TermId::ALL {
        let slug = id.id().replace(['.', '-'], "_");
        out.insert(format!("t_{slug}"), word(v, id, Say::ONE));
        out.insert(format!("t_{slug}_many"), word(v, id, Say::MANY));
        out.insert(
            format!("T_{slug}"),
            word(v, id, Say::case(WordCase::Sentence)),
        );
        out.insert(
            format!("T_{slug}_many"),
            word(v, id, Say::many_case(WordCase::Sentence)),
        );
        out.insert(format!("a_{slug}"), a_word(v, id, false));
        out.insert(format!("A_{slug}"), a_word(v, id, true));
    }
    out
}

/// What `{{ USER }}` says while the user has not given a name: it reads mid-sentence (`ask the user`).
pub const USER_UNNAMED: &str = "the user";

/// Every value of the workspace's words a template reads: [`brief_terms`], `USER` (the user's name, else
/// [`USER_UNNAMED`]) and the flag `user_named` (`{% if not user_named %}`: the name is still to ask for).
pub fn word_values(v: &Vocabulary) -> Values {
    let mut values: Values = brief_terms(v)
        .into_iter()
        .map(|(name, word)| (name, TemplateValue::Text(word)))
        .collect();
    values.insert("USER".to_owned(), v.user().unwrap_or(USER_UNNAMED).into());
    values.insert("user_named".to_owned(), v.user().is_some().into());
    values
}

/// The settings prefix of a stored term: `vocab.<id>`.
pub const VOCAB_PREFIX: &str = "vocab.";

/// The setting holding the user's name, which the prompts say in place of "the user".
pub const USER_NAME_SETTING: &str = "user.name";

/// The longest name `user.name` takes, in UTF-16 units.
pub const USER_NAME_MAX: usize = 60;

/// The terms the workspace stored over the defaults; a row whose term the table does not know is ignored.
pub fn vocab_overrides(db: &Db, key: &str) -> Result<BTreeMap<TermId, Term>, Error> {
    Ok(stored_with_prefix(db, key, VOCAB_PREFIX)?
        .into_iter()
        .filter_map(|(id, text)| {
            let term = TermId::parse(id.get(VOCAB_PREFIX.len()..)?)?;
            Some((term, Term::parse(&text)))
        })
        .collect())
}

/// The user's name: this workspace's `user.name`, else the one stored last in any workspace (one person runs the
/// host, so a name given to one main session holds in all), else none.
pub fn user_name(db: &Db, key: &str) -> Result<Option<String>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT value FROM settings WHERE id=? AND trim(value)<>''
             ORDER BY workspace=? DESC, updated_ts DESC LIMIT 1",
            [USER_NAME_SETTING, key],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|name| name.trim().to_owned()))
}

/// `user.name` as typed, refused when it is no name: more than [`USER_NAME_MAX`] characters, more than one line, or a
/// brace, backtick or angle bracket, which a template or a rule tag would read as its own syntax. Empty is allowed: it forgets the name.
pub fn check_user_name(value: &str) -> Result<(), Error> {
    let name = value.trim();
    if name.contains(['\n', '\r', '\t', '{', '}', '`', '<', '>'])
        || name.encode_utf16().count() > USER_NAME_MAX
    {
        return Err(Error::refused(format!(
            "{USER_NAME_SETTING} takes a name on one line, at most {USER_NAME_MAX} characters, no braces, backticks or angle brackets; not {}",
            overlord_core::json::repr(value)
        )));
    }
    Ok(())
}

/// The workspace's words: the defaults, then its own terms over them, and the user's name. Read at every use, so the
/// next read says the new words.
pub fn vocabulary(db: &Db, key: &str) -> Result<Vocabulary, Error> {
    Ok(Vocabulary::with(&vocab_overrides(db, key)?).with_user(user_name(db, key)?))
}

/// The words the panel shows: [`vocabulary`] on the defaults of the panel's `language`, the workspace's own terms
/// still over them. Never a prompt's: a session reads [`vocabulary`].
pub fn panel_vocabulary(db: &Db, key: &str, language: PanelLanguage) -> Result<Vocabulary, Error> {
    Ok(
        Vocabulary::in_language(&vocab_overrides(db, key)?, language)
            .with_user(user_name(db, key)?),
    )
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;

    use super::{
        Say, StateKind, Term, TermId, USER_NAME_SETTING, Vocabulary, WordCase, a_word, brief_terms,
        check_user_name, profile_title, state_word, user_name, vocabulary, word, word_values,
    };
    use crate::profile::Profile;
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_core::template::TemplateValue;

    #[test]
    fn the_table_holds_no_dropped_term_and_has_the_open_ticket() {
        let ids: Vec<&str> = TermId::ALL.iter().map(|t| t.id()).collect();
        for dropped in [
            "janitor",
            "sweep",
            "triager",
            "state.ticket.queued",
            "state.ticket.assigned",
            "state.ticket.blocked",
        ] {
            assert!(!ids.contains(&dropped), "{dropped}");
        }
        assert!(
            ids.iter()
                .all(|id| !id.starts_with("role.") && !id.starts_with("step."))
        );
        let v = Vocabulary::default();
        assert_eq!(state_word(&v, StateKind::Ticket, "open", None), "open");
        // A state the table does not know reads as itself.
        assert_eq!(state_word(&v, StateKind::Ticket, "queued", None), "queued");
        for id in ["group.review", "state.live.between", "alert.pane-gone"] {
            assert!(ids.contains(&id), "{id}");
        }
    }

    #[test]
    fn a_stored_word_overrides_its_term_and_a_dropped_or_unknown_term_is_ignored() {
        let db = testdb();
        init_workspace(&db, "/w", "L", 1.0, &WorkspaceFields::default()).unwrap();
        for (id, text) in [
            ("vocab.ticket", "quest"),
            ("vocab.janitor", "sweeper"),
            ("vocab.step.planning", "P"),
            ("vocab.nope", "x"),
        ] {
            store_value(&db, "/w", id, text, 1.0).unwrap();
        }
        let v = vocabulary(&db, "/w").unwrap();
        assert_eq!(word(&v, TermId::Ticket, Say::MANY), "quests");
        let expected = Vocabulary::with(
            &[(TermId::Ticket, Term::parse("quest"))]
                .into_iter()
                .collect(),
        );
        assert_eq!(v, expected);
    }

    #[test]
    fn the_main_session_says_its_plural_and_a_stored_name_replaces_it() {
        assert_eq!(
            word(&Vocabulary::default(), TermId::MainSession, Say::MANY),
            "main sessions"
        );
        let db = testdb();
        init_workspace(&db, "/w", "L", 1.0, &WorkspaceFields::default()).unwrap();
        store_value(&db, "/w", "vocab.main-session", "Lead", 1.0).unwrap();
        let v = vocabulary(&db, "/w").unwrap();
        assert_eq!(word(&v, TermId::MainSession, Say::ONE), "Lead");
        assert_eq!(brief_terms(&v)["t_main_session"], "Lead");
    }

    #[test]
    fn words_say_their_case_their_plural_and_their_article() {
        let v = Vocabulary::default();
        assert_eq!(
            word(&v, TermId::SpecialRoles, Say::many_case(WordCase::Title)),
            "Roles & Jobs"
        );
        assert_eq!(word(&v, TermId::Pass, Say::MANY), "passes");
        assert_eq!(word(&v, TermId::Pass, Say::ONE), "pass");
        assert_eq!(a_word(&v, TermId::Session, false), "a session");
        assert_eq!(a_word(&v, TermId::MainSession, true), "A main session");
        assert_eq!(a_word(&v, TermId::Ticket, true), "A task");
        assert_eq!(profile_title(&v, Profile::Reviewer), "The Reviewer");
        assert_eq!(Term::parse(" knight ").text(), "knight");
        assert_eq!(Term::parse("regent|regents").text(), "regent");
        assert_eq!(Term::parse("idle|idle").text(), "idle|idle");
    }

    #[test]
    fn brief_terms_give_every_term_its_six_placeholders() {
        let terms = brief_terms(&Vocabulary::default());
        assert_eq!(terms.len(), TermId::ALL.len() * 6);
        assert_eq!(terms["t_session"], "session");
        assert_eq!(terms["t_session_many"], "sessions");
        assert_eq!(terms["T_session_many"], "Sessions");
        assert_eq!(terms["a_session"], "a session");
        assert_eq!(terms["A_session"], "A session");
        assert_eq!(terms["t_main_session"], "main session");
        assert_eq!(terms["T_main_session_many"], "Main sessions");
        assert_eq!(terms["t_special_roles_many"], "roles & jobs");
        assert_eq!(terms["t_state_ticket_open"], "open");
    }

    #[test]
    fn the_vocabulary_serialises_every_term_in_table_order() {
        let value = serde_json::to_value(Vocabulary::default()).unwrap();
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), TermId::ALL.len());
        assert_eq!(keys[0], "workspace");
        assert_eq!(
            value["main-session"],
            serde_json::json!({"one": "main session", "many": "main sessions"})
        );
    }

    #[test]
    fn the_user_is_named_in_every_prompt_once_given_and_is_the_user_until_then() {
        let unnamed = word_values(&Vocabulary::default());
        assert_eq!(unnamed["USER"], TemplateValue::Text("the user".into()));
        assert_eq!(unnamed["user_named"], TemplateValue::Flag(false));
        let named = word_values(&Vocabulary::default().with_user(Some("Ada".into())));
        assert_eq!(named["USER"], TemplateValue::Text("Ada".into()));
        assert_eq!(named["user_named"], TemplateValue::Flag(true));
    }

    #[test]
    fn the_stored_user_name_is_this_workspaces_else_the_latest_given_anywhere() {
        let db = testdb();
        init_workspace(&db, "/a", "A", 1.0, &WorkspaceFields::default()).unwrap();
        init_workspace(&db, "/b", "B", 1.0, &WorkspaceFields::default()).unwrap();
        assert_eq!(user_name(&db, "/a").unwrap(), None);
        store_value(&db, "/b", USER_NAME_SETTING, " Ada ", 2.0).unwrap();
        assert_eq!(user_name(&db, "/a").unwrap().as_deref(), Some("Ada"));
        store_value(&db, "/a", USER_NAME_SETTING, "Grace", 3.0).unwrap();
        assert_eq!(user_name(&db, "/a").unwrap().as_deref(), Some("Grace"));
        assert_eq!(user_name(&db, "/b").unwrap().as_deref(), Some("Ada"));
        assert_eq!(vocabulary(&db, "/a").unwrap().user(), Some("Grace"));
    }

    #[test]
    fn a_user_name_that_a_template_would_read_as_syntax_or_that_spans_lines_is_refused() {
        assert!(check_user_name("Ada").is_ok());
        assert!(check_user_name("").is_ok());
        for bad in ["{{ x }}", "a`b", "a\nb", "</rule>", &"x".repeat(61)] {
            assert!(check_user_name(bad).is_err(), "{bad:?}");
        }
    }
}
