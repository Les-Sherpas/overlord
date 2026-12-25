//! The forward migrations: `MIGRATIONS[n]` takes a db from `user_version` n to n + 1 (`crate::migrate`). The shape of
//! the TS `MIGRATIONS` (SQL, or code where SQL alone cannot express a step), whose 103 steps `schema.sql` replaces as
//! step 1.
//!
//! - Append only. A shipped step never changes: a db that ran it never runs it again, so an edit reaches fresh dbs
//!   and no live one. `schema.sql` is step 1.
//! - One entry per step, opened by its number comment (`// 2` or `// 2: what it does`), as the TS list's entries: the
//!   number is the step's position, and the `user_version` a db reaches by running it.
//! - Each step runs in its own `BEGIN IMMEDIATE` with foreign keys off, so a step may rebuild a table others
//!   reference; on a connection that enforces foreign keys the runner then refuses a step that leaves a dangling
//!   reference (`PRAGMA foreign_key_check`). So foreign-key actions (`ON DELETE CASCADE`, `SET NULL`) do not fire
//!   inside a step: delete or update child rows explicitly. Rebuild a table as SQLite's 12-step `ALTER TABLE`
//!   procedure does: create `new_x`, copy the rows, `DROP TABLE x`, `ALTER TABLE new_x RENAME TO x`. Never rename `x`
//!   away first: since SQLite 3.26 a rename rewrites other tables' `REFERENCES` even with foreign keys off.

use std::collections::BTreeMap;

use overlord_core::json::slice_utf16;
use rusqlite::Connection;
use rusqlite::OptionalExtension as _;

use crate::{SCHEMA, Step};

/// The `watchers` table (step 22): one row per ticket, the JSON state a watcher keeps, the session cursor it last
/// read, and its schedule. A closed ticket's state stays here; the row is the state's home, not a schedule.
pub const WATCHERS_TABLE: &str = "CREATE TABLE watchers (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        slug TEXT NOT NULL,
        state TEXT,
        session TEXT,
        cursor TEXT,
        model TEXT,
        error TEXT,
        failures INTEGER NOT NULL DEFAULT 0,
        last_run_ts REAL,
        last_ok_ts REAL,
        next_run_ts REAL,
        updated_ts REAL,
        PRIMARY KEY (workspace, slug)
    ) WITHOUT ROWID";

/// The `watcher_history` table (step 22): one point per meaningful change of a ticket's state, for the progress chart
/// a later panel draws; pruned past 30 days.
pub const WATCHER_HISTORY_TABLE: &str = "CREATE TABLE watcher_history (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        slug TEXT NOT NULL,
        ts REAL NOT NULL,
        state TEXT NOT NULL,
        PRIMARY KEY (workspace, slug, ts)
    ) WITHOUT ROWID";

/// The `chat_titles` table (step 23): the chat navigator's short title of one message, written once by a model and
/// read by every chat that shows that message. Keyed by the SHA-256 of the message's key and text, so an edited text
/// is a new row and no row is ever updated; global, since a message's text is its title's only input.
pub const CHAT_TITLES_TABLE: &str = "CREATE TABLE chat_titles (
        hash TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        model TEXT NOT NULL,
        created_ts REAL NOT NULL
    ) WITHOUT ROWID";

/// The `vigie_inbox` table (step 44): one row per webhook from Vigie whose effect is done (`status` the HTTP status it
/// answered, `result` what it answered with, as JSON), so a redelivery answers the same; rows older than 30 days are
/// deleted as new ones arrive.
pub const VIGIE_INBOX_TABLE: &str = "CREATE TABLE vigie_inbox (
        id TEXT PRIMARY KEY,
        type TEXT NOT NULL,
        received_ts REAL NOT NULL,
        status INTEGER NOT NULL,
        result TEXT
    )";

/// The `host_alerts` table (step 49): alerts a process outside overlordd (a watcher in the container, a host script)
/// raised through `PUT /api/host-alerts/{key}`, by the caller's own key. `since_ts` is when the episode began and stays
/// while the caller renews it; `expires_ts` ends an episode the caller stopped renewing (null: it stays until cleared).
pub const HOST_ALERTS_TABLE: &str = "CREATE TABLE host_alerts (
        key TEXT PRIMARY KEY,
        what TEXT NOT NULL,
        why TEXT NOT NULL,
        since_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        expires_ts REAL
    )";

/// The `memory_docs` table (step 50): the local memory's corpus, one row per chunk of a workspace record it indexes
/// (`source`: a ticket's title and brief, a ticket note, a Keep in mind pin, a session transcript's message, an item a
/// session retained), keyed by `(workspace, source, ref)`. `embedding` is the chunk's unit vector as little-endian
/// f32s, computed by `embedding_model`; null until the index embeds it, and again whenever `text` changes.
pub const MEMORY_DOCS_TABLE: &str = "CREATE TABLE memory_docs (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        source TEXT NOT NULL CHECK (source IN ('subject','note','pin','session','retain')),
        ref TEXT NOT NULL,
        text TEXT NOT NULL,
        tags TEXT NOT NULL DEFAULT '[]',
        ts REAL NOT NULL,
        embedding BLOB,
        embedding_model TEXT,
        UNIQUE (workspace, source, ref)
    )";

/// `memory_fts` (step 50): the BM25 side of the local memory, an external-content FTS5 index over `memory_docs.text`
/// keyed by its rowid, kept true by the three triggers below on every write.
pub const MEMORY_FTS_TABLE: &str = "CREATE VIRTUAL TABLE memory_fts USING fts5(text, content='memory_docs', content_rowid='id', tokenize=\"unicode61 remove_diacritics 2\")";
pub const MEMORY_FTS_INSERT: &str = "CREATE TRIGGER memory_fts_ai AFTER INSERT ON memory_docs BEGIN
INSERT INTO memory_fts(rowid, text) VALUES (new.id, new.text);
END";
pub const MEMORY_FTS_DELETE: &str = "CREATE TRIGGER memory_fts_ad AFTER DELETE ON memory_docs BEGIN
INSERT INTO memory_fts(memory_fts, rowid, text) VALUES ('delete', old.id, old.text);
END";
pub const MEMORY_FTS_UPDATE: &str =
    "CREATE TRIGGER memory_fts_au AFTER UPDATE OF text ON memory_docs BEGIN
INSERT INTO memory_fts(memory_fts, rowid, text) VALUES ('delete', old.id, old.text);
INSERT INTO memory_fts(rowid, text) VALUES (new.id, new.text);
END";

/// The `memory_files` table (step 50): each session transcript the local memory indexed, with the size and mtime it
/// read, so the next pass re-reads only a file that changed.
pub const MEMORY_FILES_TABLE: &str = "CREATE TABLE memory_files (
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        path TEXT NOT NULL,
        size INTEGER NOT NULL,
        mtime REAL NOT NULL,
        PRIMARY KEY (workspace, path)
    )";

/// The `vigie_outbox` table (step 44): the events overlordd sends to Vigie, written in the transaction of the change
/// that causes one, with the columns of Vigie's `outbox`. `payload` is the event's `data` as JSON.
pub const VIGIE_OUTBOX_TABLE: &str = "CREATE TABLE vigie_outbox (
        id TEXT PRIMARY KEY,
        type TEXT NOT NULL,
        payload TEXT NOT NULL,
        coalesce_key TEXT,
        created_ts REAL NOT NULL,
        attempts INTEGER NOT NULL DEFAULT 0,
        next_ts REAL NOT NULL,
        delivered_ts REAL,
        last_status INTEGER,
        last_error TEXT
    )";

/// The sender's index over `vigie_outbox` (step 44): what is undelivered, by when it is due.
pub const VIGIE_OUTBOX_INDEX: &str =
    "CREATE INDEX vigie_outbox_due ON vigie_outbox(delivered_ts, next_ts)";

/// Step 47: Vigie is the only store of to-dos, proposals, follow-ups, reply drafts, scout cursors and scout icons, so
/// Overlord's own copies go: their tables (the full-text index of the to-dos first), the schedules and queued jobs of
/// the jobs that ran them (`scout.scan`, `notify.sync`, `followup.order`), the settings and prompt overrides that are
/// Vigie's now, and the hand-written task list. A to-do the cutover bundled lives on in Vigie; a pin that waits `until
/// todo:<id>` keeps its condition, which Vigie answers.
const NATIVE_TODOS_DROP: &str = "
    DELETE FROM cron_schedule WHERE job_id IN (
        SELECT workspace || '#' || name FROM crons WHERE action IN ('scout.scan', 'notify.sync', 'followup.order'));
    DELETE FROM crons WHERE action IN ('scout.scan', 'notify.sync', 'followup.order');
    DELETE FROM jobs WHERE type IN ('scout.scan', 'notify.sync', 'followup.order');
    DELETE FROM settings WHERE id LIKE 'scout.%' OR id IN ('todos.triage', 'replies.model', 'models.default');
    DELETE FROM prompt_overrides WHERE id IN ('voice', 'reply-draft', 'scout-scan', 'calendar-order', 'todo-triage');
    DROP TABLE IF EXISTS todos_fts;
    DROP TABLE IF EXISTS todo_events;
    DROP TABLE IF EXISTS todo_followups;
    DROP TABLE IF EXISTS todo_proposals;
    DROP TABLE IF EXISTS todo_sources;
    DROP TABLE IF EXISTS todo_subjects;
    DROP TABLE IF EXISTS todos;
    DROP TABLE IF EXISTS reply_drafts;
    DROP TABLE IF EXISTS scout_cursors;
    DROP TABLE IF EXISTS scout_seen;
    DROP TABLE IF EXISTS scout_scans;
    DROP TABLE IF EXISTS scout_unclear;
    DROP TABLE IF EXISTS scouts;
    DROP TABLE IF EXISTS source_icons;
    DROP TABLE IF EXISTS tasks;";

/// Every step, in order. `SCHEMA_VERSION` is their count.
pub const MIGRATIONS: &[Step<'static>] = &[
    // 1: the TS baseline's final schema at 798de05a, as the rewrite's layers redesigned it.
    &|c: &Connection| c.execute_batch(SCHEMA),
    // 2: an agent model setting's reset stored an empty model, which named no model instead of inheriting the
    // workspace's: a row without a model of its own holds NULL.
    &|c: &Connection| {
        c.execute_batch(
            "UPDATE agents SET model=NULL WHERE model='';
             UPDATE reviewers SET model=NULL WHERE model='';
             UPDATE scouts SET model=NULL WHERE model='';
             UPDATE triagers SET model=NULL WHERE model='';",
        )
    },
    // 3: the prompts Settings → Prompts overrides: one row per prompt the user edited, the text that runs in place of the
    // shipped default, and the default's hash when they edited it (so a later release's change to the default shows).
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE prompt_overrides (id TEXT NOT NULL PRIMARY KEY, text TEXT NOT NULL, default_sha TEXT NOT NULL, set_ts REAL NOT NULL) WITHOUT ROWID;",
        )
    },
    // 4: overlord's repository moved from spare-cycles/overlord to Les-Sherpas/overlord (`MOVE_OVERLORD`).
    &|c: &Connection| c.execute_batch(MOVE_OVERLORD),
    // 5: dispatch moves an agent into its ticket's worktree and starts the ticket itself. `subjects.pending_brief`
    // holds the prompt of a ticket not started yet (its agent was busy); `quiet_wakes` names the dispatch mails whose
    // wake is that prompt instead, so the fan-out writes them quiet.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE subjects ADD COLUMN pending_brief TEXT;
             CREATE TABLE quiet_wakes (
                project TEXT NOT NULL,
                agent TEXT NOT NULL,
                slug TEXT NOT NULL,
                ts REAL NOT NULL,
                PRIMARY KEY (project, agent, slug)
             );",
        )
    },
    // 6: `todos.state_ts`, the row's last change of state (the newest journal line whose state differs from the line
    // before it, else the creation), materialized: the Inbox's band reads it for every row of a page and of a count,
    // and the per-row window function over `todo_events` indexed nothing. Backfilled from the journal, once.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE todos ADD COLUMN state_ts REAL;
             UPDATE todos SET state_ts = COALESCE((
                SELECT e.ts FROM (
                  SELECT ts, id, state, LAG(state) OVER (ORDER BY ts, id) AS before FROM todo_events
                  WHERE todo_events.workspace = todos.workspace AND todo_events.todo_id = todos.id
                ) e WHERE e.before IS NULL OR e.before <> e.state ORDER BY e.ts DESC, e.id DESC LIMIT 1
             ), todos.created_ts);",
        )
    },
    // 7: `todos_fts`, the Inbox's search over a todo's title, body, id, the senders of the messages it cites and its
    // channels (`GET /api/todos?q=`). One row per todo, keyed by `todos.rowid`; triggers keep it true on every write
    // of a title, a text or a citation, so no writer has to remember it. Backfilled once.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE VIRTUAL TABLE todos_fts USING fts5(title, text, ident, senders, channels, tokenize=\"unicode61 remove_diacritics 2\");
             INSERT INTO todos_fts(rowid, title, text, ident, senders, channels)
               SELECT t.rowid, t.title, t.text, t.id,
                      COALESCE((SELECT group_concat(s.sender, ' ') FROM todo_sources s
                                 WHERE s.workspace=t.workspace AND s.todo_id=t.id), ''),
                      COALESCE((SELECT group_concat(DISTINCT s.channel) FROM todo_sources s
                                 WHERE s.workspace=t.workspace AND s.todo_id=t.id), t.source)
                 FROM todos t;
CREATE TRIGGER todos_fts_ai AFTER INSERT ON todos BEGIN
INSERT INTO todos_fts(rowid,title,text,ident,senders,channels) VALUES (new.rowid,new.title,new.text,new.id,'',COALESCE((SELECT group_concat(DISTINCT s.channel) FROM todo_sources s WHERE s.workspace=new.workspace AND s.todo_id=new.id),new.source));
END;
CREATE TRIGGER todos_fts_au AFTER UPDATE OF title,text,id ON todos BEGIN
UPDATE todos_fts SET title=new.title,text=new.text,ident=new.id WHERE rowid=new.rowid;
END;
CREATE TRIGGER todos_fts_ad AFTER DELETE ON todos BEGIN
DELETE FROM todos_fts WHERE rowid=old.rowid;
END;
CREATE TRIGGER todo_sources_fts_ai AFTER INSERT ON todo_sources BEGIN
UPDATE todos_fts SET senders=(SELECT COALESCE(group_concat(s.sender,' '),'') FROM todo_sources s WHERE s.workspace=new.workspace AND s.todo_id=new.todo_id),channels=(SELECT COALESCE(group_concat(DISTINCT s.channel),'') FROM todo_sources s WHERE s.workspace=new.workspace AND s.todo_id=new.todo_id) WHERE rowid=(SELECT rowid FROM todos WHERE workspace=new.workspace AND id=new.todo_id);
END;
CREATE TRIGGER todo_sources_fts_ad AFTER DELETE ON todo_sources BEGIN
UPDATE todos_fts SET senders=(SELECT COALESCE(group_concat(s.sender,' '),'') FROM todo_sources s WHERE s.workspace=old.workspace AND s.todo_id=old.todo_id),channels=COALESCE((SELECT group_concat(DISTINCT s.channel) FROM todo_sources s WHERE s.workspace=old.workspace AND s.todo_id=old.todo_id),(SELECT COALESCE(source,'') FROM todos WHERE workspace=old.workspace AND id=old.todo_id)) WHERE rowid=(SELECT rowid FROM todos WHERE workspace=old.workspace AND id=old.todo_id);
END;",
        )
    },
    // 8: a lead pin says how it ends: on a condition (`until_kind`/`until_ref`: a pull request merged or closed, a
    // ticket closed, a todo closed), at `expires_ts`, or, for a document pin (`kind='doc'`, `path`), when its file
    // goes. `checked_ts` spaces out the GitHub reads of a pull request the merge queue does not know. The lead pins
    // already open name none of these, so each gets a day from the upgrade, as a new note with no condition would.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE pins ADD COLUMN kind TEXT NOT NULL DEFAULT 'note' CHECK (kind IN ('note','doc'));
             ALTER TABLE pins ADD COLUMN until_kind TEXT CHECK (until_kind IS NULL OR until_kind IN ('pr','ticket','todo'));
             ALTER TABLE pins ADD COLUMN until_ref TEXT;
             ALTER TABLE pins ADD COLUMN expires_ts REAL;
             ALTER TABLE pins ADD COLUMN path TEXT;
             ALTER TABLE pins ADD COLUMN checked_ts REAL;
             UPDATE pins SET expires_ts = CAST(strftime('%s','now') AS REAL) + 86400
              WHERE source IS NULL AND done_ts IS NULL;",
        )
    },
    // 9: a todo's own channel and when its message was sent (`crate::citation::provenance`), materialized: the
    // Inbox filters, counts and draws by the channel, and orders its age by the message's time, for every row of a page.
    // An accepted proposal cites no message row, only `gmail-work:<id> (…)` in its source, which SQL cannot read a
    // channel's time from; so the backfill runs here, once, and the todo store writes both from then on.
    &backfill_provenance,
    // 10: a scout source's own icon, which the user uploads in Settings → Scout in place of the source's logo: one per
    // (workspace, source), a PNG, JPEG or WebP the API checked, addressed by `sha` (its bytes' hash) in its URL.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE source_icons (workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE, source TEXT NOT NULL, mime TEXT NOT NULL, bytes BLOB NOT NULL, sha TEXT NOT NULL, set_ts REAL NOT NULL, PRIMARY KEY (workspace, source)) WITHOUT ROWID;",
        )
    },
    // 11: `lead.do-skill` (the web composer put `/skill:do ` before each brief typed to the lead) is gone; its rows go.
    // `dispatch.do-skill` decides when a ticket's prompt is typed whether it starts with `/skill:do `, so a ticket
    // waiting to start (`subjects.pending_brief`) holds its text alone: the prefix the dispatch stored goes.
    &|c: &Connection| {
        c.execute_batch(
            "DELETE FROM settings WHERE id = 'lead.do-skill';
             UPDATE subjects SET pending_brief = substr(pending_brief, 11) WHERE pending_brief LIKE '/skill:do %';",
        )
    },
    // 12: `noise`, a todo state: the scout was wrong, it was never a todo. `todos.state`'s CHECK admits it (`allow_noise`).
    &allow_noise,
    // 13: the todo state `investigating` is `in_progress`, whatever put it there (an investigation, a hand-off to the
    // lead, a commitment): its rows, its journal, its CHECK and its words' settings (`rename_in_progress`).
    &rename_in_progress,
    // 14: a todo's follow-ups: what the scout proposed the user do about its message besides the todo itself, a yes/no
    // answer to its sender, one change to their calendar, or a commitment they accept or refuse, executed only on their
    // click. Each row carries the message it answers (an accepted proposal's todo cites none in `todo_sources`), keyed by
    // the todo's id, which is its proposal's. `todos.commitment` flags a todo the user committed to.
    &|c: &Connection| c.execute_batch(FOLLOWUPS),
    // 15: commitments the user makes themselves. `todos.commitment` says who it came from, `1` asked of them (they accepted the
    // sender's ask), `2` made by them (they wrote that they would do it); `todos.due_ts` is its deadline; a follow-up of kind
    // `done` tells its person it is done. Both CHECKs are edited in place (`edit_table_sql`), so `todos_fts` keeps its
    // rowids.
    &own_commitments,
    // 16: the clients' bearer tokens (`overlord::store::tokens`), stored as their SHA-256 only: an agent's, minted at
    // each spawn of its rpc child (the previous one revoked), and the user's own, one per client they enroll. A client
    // proves who it is with one; nothing reads a shared filesystem.
    &|c: &Connection| c.execute_batch(CLIENT_TOKENS),
    // 17: a todo's age is when its message was sent, and a proposal held that only as the id in its `source`, which on
    // `WhatsApp` and iMessage spells no time: its todo had none, and showed when it was recorded instead.
    // `todo_proposals.msg_ts` keeps the message's time from the scan to the accept; the todos and pending proposals
    // already missing it take their messages' earliest time from the citations and follow-ups that carry one.
    &|c: &Connection| c.execute_batch(PROPOSAL_SENT),
    // 18: a todo's journal carries its level, so Undo takes back a level change as it does a state change. The lines
    // written before it carry the todo's level as it stands: none of them then reads as a level change.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE todo_events ADD COLUMN level TEXT NOT NULL DEFAULT 'NONE' CHECK (level IN ('CRITICAL','HIGH','MEDIUM','LOW','NONE'));
             UPDATE todo_events SET level = COALESCE(
               (SELECT t.level FROM todos t WHERE t.workspace = todo_events.workspace AND t.id = todo_events.todo_id),
               'NONE');",
        )
    },
    // 19: the lead's own `ask` tool returns at once, so its asks are kept beside the blocking forms: `asks.kind` says
    // which (`form`, every row before it; `tool`, keyed by its tool call in `request`, with no child pid).
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE asks ADD COLUMN kind TEXT NOT NULL DEFAULT 'form' CHECK (kind IN ('form','tool'));",
        )
    },
    // 20: the provider fallback is a temporary override, not a model change: `model_overrides` records the agent, the
    // ticket it covers, the model its row holds and the fallback it runs, so overlordd never rewrites `agents.model`
    // and the agent goes back when that ticket ends. Agents an earlier fallback left on the fallback model (its
    // `[provider-fallback] <agent> moved to <model>` mail carries the model it moved from) get an override too, so
    // they go back at their next ticket boundary (`backfill_overrides`).
    &|c: &Connection| {
        c.execute_batch(MODEL_OVERRIDES)?;
        backfill_overrides(c)
    },
    // 21: the lead guard (`guard.lead`, the setting that made the lead's session refuse the work itself) is gone;
    // its stored rows go with it.
    &|c: &Connection| c.execute_batch("DELETE FROM settings WHERE id = 'guard.lead';"),
    // 22: the watchers: one row per ticket (its last validated `TicketState` JSON, the session file and cursor it read,
    // its model, the last error and its schedule) and one history table for the progress chart. A closed ticket keeps
    // its state; a row's `next_run_ts` is its schedule (`NULL`: paused), so a restart resumes every row and no orphan
    // exists.
    &|c: &Connection| c.execute_batch(&format!("{WATCHERS_TABLE};\n{WATCHER_HISTORY_TABLE};")),
    // 23: the chat navigator's model-written titles, one row per message key and text (`CHAT_TITLES_TABLE`).
    &|c: &Connection| c.execute_batch(CHAT_TITLES_TABLE),
    // 24: no agents: every child process is a session (one sessions table, its profile and the main flag replace the four
    // role tables and the lead's columns on workspaces), and every name of one is a session's.
    &sessions_step,
    // 25: overlord's repository is spare-cycles/overlord again, Les-Sherpas/overlord a fork (`MOVE_OVERLORD_HOME`).
    &|c: &Connection| c.execute_batch(MOVE_OVERLORD_HOME),
    // 26: `sessions.omp_session` names no other runtime any more: it is the session's file, `session_file`.
    &|c: &Connection| {
        c.execute_batch("ALTER TABLE sessions RENAME COLUMN omp_session TO session_file;")
    },
    // 27: the schedules and templates move to croner and Jinja: every stored schedule in croner's crontab
    // (`croner_schedule`: weekdays 1 = Monday … 7 = Sunday, `last` is `L`, a bare `a/step` a range to the field's
    // end), and every stored prompt override and rule amendment in Jinja's tags (`jinja_tags`).
    &|c: &Connection| {
        rewrite_texts(
            c,
            "SELECT rowid, schedule FROM crons",
            "UPDATE crons SET schedule=? WHERE rowid=?",
            croner_schedule,
        )?;
        rewrite_texts(
            c,
            "SELECT rowid, schedule FROM cron_schedule",
            "UPDATE cron_schedule SET schedule=? WHERE rowid=?",
            croner_schedule,
        )?;
        rewrite_texts(
            c,
            "SELECT id, text FROM prompt_overrides",
            "UPDATE prompt_overrides SET text=? WHERE id=?",
            jinja_tags,
        )?;
        rewrite_texts(
            c,
            "SELECT rowid, text FROM rule_amendments",
            "UPDATE rule_amendments SET text=? WHERE rowid=?",
            jinja_tags,
        )
    },
    // 28: passkeys are verified by webauthn-rs, which keeps its own credential and ceremony state: a passkey row holds
    // its `Passkey` JSON and the last counter a login showed (`WEB_PASSKEYS_TABLE`), a challenge row its ceremony's
    // state (`WEB_CHALLENGES_TABLE`). The passkeys registered before are not converted: they, the challenges and the
    // sessions they minted, and the enrollment flag go, so the next visit makes a first passkey with the enrollment
    // token, as a fresh install does.
    &|c: &Connection| {
        c.execute_batch(&format!(
            "DROP TABLE web_passkeys;
             {WEB_PASSKEYS_TABLE};
             DROP TABLE web_challenges;
             {WEB_CHALLENGES_TABLE};
             DELETE FROM web_sessions;
             DELETE FROM web_meta WHERE key = 'enrolled';"
        ))
    },
    // 29: the merge queue is gone: an orchestrator session grants each pull request a merge ticket and the worker
    // merges it itself (`MERGE_TICKETS`). A queue row still in the lane becomes a `requested` ticket on its head.
    // `sessions.profile` admits the `orchestrator`, edited in place as step 12's CHECK.
    &|c: &Connection| {
        c.execute_batch(&format!(
            "{MERGE_TICKET_TABLE};\n{MERGE_TICKET_STATE};\n{MERGE_TICKETS}"
        ))?;
        edit_table_sql(
            c,
            "sessions",
            "'triager','reviewer'))",
            "'triager','reviewer','orchestrator'))",
            29,
        )
    },
    // 30: a scout is a source switched on, not a session: `scout_scans` holds each enabled source's scan times
    // (`SCOUT_SCANS_TABLE`), seeded from the live per-source scout sessions; the scan model is the stored setting
    // `scout.model`, seeded from those sessions' most frequent model; a proposal the triage could not settle carries
    // `unsure_ts`. What the removed scout and triager sessions leave orphaned goes (`SCOUT_SCANS_STEP`). The `sessions`
    // rows stay, for overlordd's boot to retire with their homes.
    &|c: &Connection| c.execute_batch(&format!("{SCOUT_SCANS_TABLE};\n{SCOUT_SCANS_STEP}")),
    // 31: Mimic is the only model gateway: a stored model of Anthropic's own API names the same model on Mimic
    // (`anthropic/<id>[:level]` → `mimic/<id>[:level]`) in the model settings, the sessions, the workspaces and the
    // provider fallback's overrides; the "Delegate everything to Mimic" mode's rows go (`MIMIC_REFS`).
    &|c: &Connection| c.execute_batch(MIMIC_REFS),
    // 32: a session's name is reserved for good in `session_names` (`swarm::names`): the names the mail backend and
    // the sessions already used are carried over, so none is picked or given twice.
    &|c: &Connection| c.execute_batch(&format!("{SESSION_NAMES_TABLE};\n{SESSION_NAMES_SEED}")),
    // 33: sessions talk over omp's IRC, and overlordd tells them by prompt: the mailbox (`mail_*`), the wake fan-out
    // (`wake_*`) and the tickets' thread and reply state go, `quiet_wakes` is `starting_tickets` (the tickets whose
    // start is a session's next prompt), and the rows that named the mailbox are deleted (`MAILBOX_GONE`). A stored
    // prompt override or rule amendment that placed `{{ MAIL_START }}` places `{{ PEERS_START }}` (`peers_start`).
    &|c: &Connection| {
        c.execute_batch(MAILBOX_GONE)?;
        rewrite_texts(
            c,
            "SELECT id, text FROM prompt_overrides",
            "UPDATE prompt_overrides SET text=? WHERE id=?",
            peers_start,
        )?;
        rewrite_texts(
            c,
            "SELECT rowid, text FROM rule_amendments",
            "UPDATE rule_amendments SET text=? WHERE rowid=?",
            peers_start,
        )
    },
    // 34: `subjects.started_ts` is when the ticket became its session's running ticket after its creation: its start
    // prompt sent (a waiting ticket's, a reassignment's), the ticket ahead of it gone, or it handed to the session. A
    // watcher reads no turn older than that (else `created_ts`): a reused session's conversation before it is another
    // ticket's.
    &|c: &Connection| c.execute_batch("ALTER TABLE subjects ADD COLUMN started_ts REAL;"),
    // 35: Gmail is read and sent through the Google MCP servers, which own the OAuth clients and the quota: the
    // per-account quota ledger (`gmail_spend`) goes.
    &|c: &Connection| c.execute_batch("DROP TABLE gmail_spend"),
    // 36: a ticket's pull request carries its checks' verdict as the PR facts pass last read it (`pass`, `pending`,
    // `fail`, `none`; NULL while unread), so the Tasks page can say a ticket waits on its CI.
    &|c: &Connection| c.execute_batch("ALTER TABLE subjects ADD COLUMN pr_checks TEXT;"),
    // 37: a closed ticket's watcher state reads how it closed, at full progress, as `tickets::close` stamps it from
    // now on (`FINAL_STATES`): a state a run wrote mid-turn before the close is no longer what it shows forever.
    &|c: &Connection| c.execute_batch(FINAL_STATES),
    // 38: an ask records who settled it through the API (`answered_by`: the user, from the panel), and its id is what the
    // main session reads it by (`ask show`): a `tool` ask's `request`, the tool call its `[ask <id>]` message names.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE asks ADD COLUMN answered_by TEXT;
             CREATE INDEX asks_by_request ON asks(request);",
        )
    },
    // 39: a watcher's model once wrote call markup (`…</parameter> <parameter name="progress">0.93`) into the free
    // text of its state: `waiting_on`, `summary` and `confidence.reason` of every stored state and history point are
    // cut at the first marker, as `watcher::state::parse` now cuts a new one (`cut_call_markup`). A row without a marker
    // stays as it is, and a second run finds nothing.
    &cut_call_markup,
    // 40: what a scan's judge could not tie to the user waits in the Inbox's To check list (`SCOUT_UNCLEAR_TABLE`), one row
    // per message, instead of a notice to the main session.
    &|c: &Connection| c.execute_batch(SCOUT_UNCLEAR_TABLE),
    // 41: the artifacts agents publish with `overlord lavish` (`lavish::store`): one row per HTML file, owned by its
    // authoring session and ticket, `open` while the ticket lives, `archived` as one file after it closes.
    &|c: &Connection| c.execute_batch(&format!("{ARTIFACTS_TABLE};\n{ARTIFACTS_OPEN_FILE};")),
    // 42: a merge ticket's review can follow its merge (`async_review`: granted on a low-risk head with its verdict
    // pending; `async_settled_ts`: when that late verdict was acted on), a verdict says whether its findings are
    // severe, and each head of a pull request keeps what a rebase must not change (`merge_head_facts`: its patch id,
    // changed files and changed lines).
    &|c: &Connection| c.execute_batch(MERGE_FLOW),
    // 43: an experiment's arm for each ticket (`experiment::pipelines_ab`): `control`, `treatment`, or `excluded` with
    // its reason, and the session that ran the ticket once it is recorded, so a relaunch of that session keeps its arm.
    &|c: &Connection| {
        c.execute_batch(&format!(
            "{EXPERIMENT_ASSIGNMENTS_TABLE}; {EXPERIMENT_ASSIGNMENTS_BY_SESSION};"
        ))
    },
    // 44: the contract with Vigie (the to-do service): its webhooks overlordd took (`vigie_inbox`, deduped by id) and
    // the events overlordd sends it (`vigie_outbox`, kept until Vigie takes each). The to-do tables are not touched.
    &|c: &Connection| {
        c.execute_batch(&format!(
            "{VIGIE_INBOX_TABLE};\n{VIGIE_OUTBOX_TABLE};\n{VIGIE_OUTBOX_INDEX};"
        ))
    },
    // 45: a merge train's carried pull requests (`merge_train_member`), one row per pull request a train PR's ticket
    // carries; the carried PR's own ticket is `carried` while its row is active.
    &|c: &Connection| {
        c.execute_batch(MERGE_TRAIN_MEMBER_TABLE)?;
        c.execute_batch(MERGE_TRAIN_MEMBER_ACTIVE)
    },
    // 46: the pull requests of a work ticket (`ticket_prs`: one row per pull request, open, merged or closed, owned by
    // one ticket) and when overlordd last read each ticket's set (`ticket_pr_reads`): an open one holds its ticket open.
    &|c: &Connection| {
        c.execute_batch(TICKET_PRS_TABLE)?;
        c.execute_batch(TICKET_PRS_SLUG_INDEX)?;
        c.execute_batch(TICKET_PR_READS_TABLE)
    },
    // 47: Vigie is the only to-do store: Overlord's own to-do, scout, reply and task tables, their schedules, jobs and
    // settings are dropped (`NATIVE_TODOS_DROP`).
    &|c: &Connection| c.execute_batch(NATIVE_TODOS_DROP),
    // 48: alerts raised from outside overlordd (`host_alerts`), shown on every workspace's panel.
    &|c: &Connection| c.execute_batch(HOST_ALERTS_TABLE),
    // 49: a merge train is recorded and visible from the moment its driver declares it, before its pull request
    // exists (`merge_train`, with its carriages tied to it and remembering what landed them).
    &merge_train_step,
    // 50: the local memory (`memory.backend` local): its corpus with embeddings (`memory_docs`), its BM25 index
    // (`memory_fts`) and the session transcripts it read (`memory_files`). Empty until the backend indexes.
    &|c: &Connection| {
        c.execute_batch(&format!(
            "{MEMORY_DOCS_TABLE};\n{MEMORY_FTS_TABLE};\n{MEMORY_FTS_INSERT};\n{MEMORY_FTS_DELETE};\n\
             {MEMORY_FTS_UPDATE};\n{MEMORY_FILES_TABLE};"
        ))
    },
    // 51: `dispatch.do-skill` is gone with the `do` skill: a ticket starts on its brief alone. Its rows go.
    &|c: &Connection| c.execute_batch("DELETE FROM settings WHERE id = 'dispatch.do-skill';"),
    // 52: the pipelines A/B is gone: its assignments table and its settings rows go.
    &|c: &Connection| {
        c.execute_batch(
            "DROP TABLE experiment_assignments;
             DELETE FROM settings WHERE id LIKE 'experiment.pipelines_ab.%';",
        )
    },
    // 53: the strike system is gone: its table, its candidates and its index go. A candidate points at a strike, so it
    // goes first.
    &|c: &Connection| {
        c.execute_batch(
            "DROP TABLE strike_candidates;
             DROP TABLE strikes;",
        )
    },
    // 54: a ticket's history (`ticket_history`), append-only, filled from the notes, watcher history, waits, merge
    // events, reviews and lifecycle stamps the db already held.
    &crate::history::create_and_backfill,
    // 55: a merge ticket becomes a merge slot (`merge_slot`): ordered before its pull request exists, attached when it
    // does, called by the orchestrator instead of granted. Every existing ticket becomes a slot with its state, age,
    // review and call time; the event log and the train carriages are rekeyed by slot; `merge_ticket` is dropped.
    &merge_slot_step,
    // 56: the supervisor's stagnation notices (`stalled`, and `stalled-again` once it escalates) are pushes it records,
    // so one episode is told once and escalated once. Every existing row satisfies the wider CHECK: edited in place.
    &|c: &Connection| {
        edit_table_sql(
            c,
            "supervisor_pushes",
            "'ship','blocked'))",
            "'ship','blocked','stalled','stalled-again'))",
            56,
        )
    },
    // 57: a Keep in mind pin has a one-line `title`; a note's `text` is its optional Markdown body, a document's is empty
    // (its title is all it has). A note's title comes from its text: a leading `**bold**` headline (removed from the
    // body), else its first sentence, truncated; a document's is its old `text`.
    &pin_titles_step,
    // 58: a note's body that opens with a paragraph equal to its title loses that paragraph. Step 57 shipped in v8.5.0
    // before its backfill stopped repeating the title, and an edited step never re-runs on a db already at 57.
    &pin_body_without_title_step,
    // 59: the main session's profile is `lead`, not `soul`, and its prompt is two: the Lead System (the default's
    // `lead-system`) and the Lead Personality. A stored `soul` prompt override becomes the Lead Personality override
    // (`lead_step`); the `sessions` rows, their CHECKs and the per-profile access settings follow.
    &lead_step,
    // 60: a review request waiting past `reviewers.queue-minutes` is told to the main session once: `escalated_ts` is
    // when, so the notice is never repeated. `requeued_ts` is when a request taken back from a dead reviewer went back
    // to the queue; its wait counts from there.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE review_requests ADD COLUMN escalated_ts REAL;
             ALTER TABLE review_requests ADD COLUMN requeued_ts REAL;",
        )
    },
    // 61: a merge slot keeps what its head's checks said at overlordd's last read (`ci_head` the head read, `ci_red` the
    // failed checks as JSON, `ci_pending` how many still run, `ci_red_since` when that head turned red), the head it
    // was marked ready on over its red checks and their names (`ci_override_head`, `ci_override_checks`: those checks on
    // that head no longer hold it back), and the supervisor's `ci-red` push (a red head left unattended) is recorded
    // once per episode: the wider CHECK is edited in place, as step 56's.
    &ci_red_step,
    // 62: a review request remembers when its idle reviewer was nudged (`nudged_ts`) and which reviewers held it and
    // gave no verdict (`passed_over`, a JSON array of names), so the pool nudges once and never hands it back to them.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE review_requests ADD COLUMN nudged_ts REAL;
             ALTER TABLE review_requests ADD COLUMN passed_over TEXT NOT NULL DEFAULT '[]';",
        )
    },
    // 63: `gh pr merge --admin` becomes the user's ladder (`merge.admin`): the main session, on the user's word, gives a
    // session a yes, stored in `admin_merge_grant` (one pull request under `ask-every-time`, its repository — `pr` 0,
    // since a key column is never NULL — under the other two levels, the first lapsing; one row per session it is
    // for, so a yes is never another's to spend or end), and every request, yes, end and allowed merge lands in
    // `admin_merge_event`.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE admin_merge_grant (
                workspace TEXT NOT NULL,
                repo TEXT NOT NULL,
                pr INTEGER NOT NULL,
                session TEXT NOT NULL,
                level TEXT NOT NULL CHECK (level IN ('ask-every-time','ask-until-revoked','ask-once')),
                granted_by TEXT NOT NULL,
                granted_ts REAL NOT NULL,
                expires_ts REAL,
                PRIMARY KEY (workspace, repo, pr, session)
            ) WITHOUT ROWID;
            CREATE TABLE admin_merge_event (
                id INTEGER PRIMARY KEY,
                workspace TEXT NOT NULL,
                repo TEXT NOT NULL,
                pr INTEGER,
                session TEXT NOT NULL,
                kind TEXT NOT NULL CHECK (kind IN ('requested','granted','revoked','merged')),
                detail TEXT NOT NULL DEFAULT '',
                ts REAL NOT NULL
            );
            CREATE INDEX admin_merge_event_by_pr ON admin_merge_event (workspace, repo, pr, ts DESC);",
        )
    },
    // 64: overlord and mimic moved to the GitHub organisation Les-Sherpas for good (step 25's `spare-cycles/overlord`
    // home is gone): every row naming `spare-cycles/overlord` or `spare-cycles/mimic` names the Les-Sherpas repository
    // (`move_repo`), the stale spare-cycles lane settings go, and the update channel `spare-cycles` is `repository`.
    &|c: &Connection| {
        c.execute_batch(&move_repo("spare-cycles/overlord", "Les-Sherpas/overlord"))?;
        c.execute_batch(&move_repo("spare-cycles/mimic", "Les-Sherpas/mimic"))?;
        c.execute_batch(
            "UPDATE settings SET value = 'repository' WHERE id = 'upgrade.channel' AND value = 'spare-cycles';",
        )
    },
    // 65: the main session sets and clears the secrets overlord reads itself (`secrets::self_service`). The user
    // authorises one change at a time (`secret_tool_grant`: one row per secret and action, spent by the change it
    // lets through), and every attempt, applied or refused, lands in `secret_tool_audit`, never with a value; the
    // 15-minute cooldown reads the newest `applied` row.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE secret_tool_grant (
                scope TEXT NOT NULL CHECK (scope IN ('perso','work')),
                name TEXT NOT NULL,
                action TEXT NOT NULL CHECK (action IN ('set','clear')),
                granted_by TEXT NOT NULL,
                granted_ts INTEGER NOT NULL,
                expires_ts INTEGER NOT NULL,
                PRIMARY KEY (scope, name, action)
            ) WITHOUT ROWID;
            CREATE TABLE secret_tool_audit (
                id INTEGER PRIMARY KEY,
                ts INTEGER NOT NULL,
                scope TEXT NOT NULL,
                name TEXT NOT NULL,
                action TEXT NOT NULL,
                by TEXT NOT NULL,
                authorized_by TEXT,
                outcome TEXT NOT NULL CHECK (outcome IN ('applied','refused')),
                detail TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX secret_tool_audit_by_outcome ON secret_tool_audit (outcome, ts DESC);",
        )
    },
    // 66: the sweeper, a standing session per workspace, checks the open Keep in mind notes on its `sweeper-pass`
    // schedule (`sessions.profile` admits it, edited in place as step 29's CHECK). A note says which of the main
    // session's three kinds it is (`pins.keep_kind`: a decision taken, a step only the user can take, an irreversible act
    // waiting on their go); a note the sweeper closed on a condition it verified names it (`resolved_by`) and the
    // evidence (`evidence`), and `told_ts` is when its resolution was broadcast. `sweeper_checks` holds each note's
    // last check, so an unchanged note waits out its recheck time; `sweeper_runs` is each pass's record.
    &|c: &Connection| {
        edit_table_sql(
            c,
            "sessions",
            "'triager','reviewer','orchestrator'))",
            "'triager','reviewer','orchestrator','sweeper'))",
            66,
        )?;
        edit_table_sql(
            c,
            "job_state",
            "'supervisor','janitor'))",
            "'supervisor','janitor','sweeper'))",
            66,
        )?;
        c.execute_batch(
            "ALTER TABLE pins ADD COLUMN keep_kind TEXT
                CHECK (keep_kind IS NULL OR keep_kind IN ('decision','user-only','irreversible'));
            ALTER TABLE pins ADD COLUMN resolved_by TEXT;
            ALTER TABLE pins ADD COLUMN evidence TEXT;
            ALTER TABLE pins ADD COLUMN told_ts REAL;
            CREATE TABLE sweeper_checks (
                workspace TEXT NOT NULL,
                pin_id TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                checked_ts REAL NOT NULL,
                PRIMARY KEY (workspace, pin_id)
            ) WITHOUT ROWID;
            CREATE TABLE sweeper_runs (
                id INTEGER PRIMARY KEY,
                workspace TEXT NOT NULL,
                ts REAL NOT NULL,
                outcome TEXT NOT NULL CHECK (outcome IN ('sent','skipped','aborted','error')),
                open INTEGER NOT NULL DEFAULT 0,
                sent TEXT NOT NULL DEFAULT '[]',
                resolved TEXT NOT NULL DEFAULT '[]',
                detail TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX sweeper_runs_by_ts ON sweeper_runs (workspace, ts DESC);",
        )
    },
    // 67: why a pin ended, recorded as it ends (`pins.end_reason`): the Brief's Done part says it without working it out
    // again from today's state. Rows that ended before have none; the reader infers theirs.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE pins ADD COLUMN end_reason TEXT
                CHECK (end_reason IS NULL OR end_reason IN
                  ('done','swept','expired','ticket','pr','todo','file','artifact','replaced'));",
        )
    },
    // 68: oh-my-pi moved from spare-cycles to Les-Sherpas: its lane rows follow (`move_repo`), and the lane's stored
    // account override (a personal account, who cannot see the repository) goes, so `github.accounts` names the account again.
    &|c: &Connection| {
        c.execute_batch(&move_repo("spare-cycles/oh-my-pi", "Les-Sherpas/oh-my-pi"))?;
        c.execute_batch(
            "DELETE FROM settings WHERE id = 'merge.repo.Les-Sherpas/oh-my-pi.account';",
        )
    },
    // 69: voice input is gone: its option (`voice.ptt`), the speech cleaner role's settings and its prompt override go.
    &|c: &Connection| {
        c.execute_batch(
            "DELETE FROM settings WHERE id IN ('voice.ptt', 'voice.cleaner', 'voice.cleaner.model');
             DELETE FROM prompt_overrides WHERE id = 'speech-cleaner';",
        )
    },
    // 70: `skill_entry_drops`: the role skill entries (`@<source>`, `-@<source>`) the boot rewrite of removed skill
    // sources (`overlord::skill_source_entries`) could not resolve and dropped, for Settings → Skills to show until
    // dismissed.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE skill_entry_drops (
                workspace TEXT NOT NULL,
                setting TEXT NOT NULL,
                entry TEXT NOT NULL,
                dropped_ts REAL NOT NULL,
                PRIMARY KEY (workspace, setting, entry)
            ) WITHOUT ROWID;",
        )
    },
    // 71: the merge lanes give way to one option. Each workspace's lane switches (`merge.enabled.*`) collapse into
    // `merge.auto-merge` (`ask` when any lane was on, else `no`), the lane facts table and the per-repo account and
    // method rows go (an account moves to the owner's `github.accounts` entry), `merge.default-off` becomes
    // `merge.deploys`, and a slot remembers its repository's default branch.
    &auto_merge_step,
    // 72: the documentalist, a ticket session that produces reports, documents and artifacts and never opens the
    // delivery cycle (`sessions.profile` admits it, edited in place as step 66's CHECK). Its truth-first work runs on the
    // `research` and `cite-or-refuse` skills, which no other profile loads: a role skill setting already stored gains
    // their two denials (`deny_documentalist_skills`).
    &|c: &Connection| {
        edit_table_sql(
            c,
            "sessions",
            "'orchestrator','sweeper'))",
            "'orchestrator','sweeper','documentalist'))",
            72,
        )?;
        deny_documentalist_skills(c)
    },
    // 73: a plain `git push` to a protected branch becomes the user's ladder too (`guard.push`, as `merge.admin` is for
    // `--admin`): the main session, on the user's word, gives a session a yes, stored in `protected_push_grant` (one
    // row per repository, branch and session; under `ask-every-time` it is spent by the push it lets through, under
    // the other two it covers the branch until it lapses or is revoked), and every request, yes, end and push lands in
    // `protected_push_event`.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE protected_push_grant (
                workspace TEXT NOT NULL,
                repo TEXT NOT NULL,
                branch TEXT NOT NULL,
                session TEXT NOT NULL,
                level TEXT NOT NULL CHECK (level IN ('ask-every-time','ask-until-revoked','ask-once')),
                granted_by TEXT NOT NULL,
                granted_ts REAL NOT NULL,
                expires_ts REAL,
                PRIMARY KEY (workspace, repo, branch, session)
            ) WITHOUT ROWID;
            CREATE TABLE protected_push_event (
                id INTEGER PRIMARY KEY,
                workspace TEXT NOT NULL,
                repo TEXT NOT NULL,
                branch TEXT NOT NULL,
                session TEXT NOT NULL,
                kind TEXT NOT NULL CHECK (kind IN ('requested','granted','revoked','pushed')),
                detail TEXT NOT NULL DEFAULT '',
                ts REAL NOT NULL
            );
            CREATE INDEX protected_push_event_by_branch ON protected_push_event (workspace, repo, branch, ts DESC);",
        )
    },
    // 74: `plugin_grants`: the permission set and omp components of each plugin the user allowed, as the sha256 key
    // `overlord::plugins::grants` computes. One row per plugin, global to the host: a changed key is asked again.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE plugin_grants (
                plugin_id TEXT NOT NULL PRIMARY KEY,
                key_sha256 TEXT NOT NULL,
                granted_ts REAL NOT NULL
            ) WITHOUT ROWID;",
        )
    },
    // 75: `plugin_storage`: the JSON values a plugin keeps per workspace (`overlord::plugins::storage`), at most 1 MiB of
    // keys and values per plugin and workspace.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE plugin_storage (
                workspace TEXT NOT NULL,
                plugin_id TEXT NOT NULL,
                key TEXT NOT NULL,
                value TEXT NOT NULL,
                updated_ts REAL NOT NULL,
                PRIMARY KEY (workspace, plugin_id, key)
            ) WITHOUT ROWID;",
        )
    },
    // 76: distributed Overlord's node registry (docs/design/distributed-overlord), global to the host. `nodes`: one row
    // per machine enrolled or waiting to enroll, with its pending code's SHA-256 and expiry until it is redeemed, the
    // Mimic hub instance its model calls go through (a name; the key stays on the node), and `revoked_ts` once revoked
    // (the row stays so an id is never reused; one live row per name). `node_keys`: each node's Ed25519 public keys,
    // base64url; deleting one ends what it proves. `replica_leases`: the single writer of each replica and its epoch,
    // a NULL holder being the central.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE nodes (
                id TEXT NOT NULL PRIMARY KEY,
                name TEXT NOT NULL,
                code_sha256 TEXT UNIQUE,
                code_expires_ts REAL,
                issued_ts REAL NOT NULL,
                enrolled_ts REAL,
                revoked_ts REAL,
                mimic_instance TEXT,
                CHECK ((code_sha256 IS NULL) = (code_expires_ts IS NULL))
            ) WITHOUT ROWID;
            CREATE UNIQUE INDEX nodes_live_name ON nodes (name) WHERE revoked_ts IS NULL;
            CREATE TABLE node_keys (
                public_key TEXT NOT NULL PRIMARY KEY,
                node TEXT NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
                added_ts REAL NOT NULL
            ) WITHOUT ROWID;
            CREATE INDEX node_keys_by_node ON node_keys (node);
            CREATE TABLE replica_leases (
                replica TEXT NOT NULL PRIMARY KEY,
                holder TEXT REFERENCES nodes(id),
                epoch INTEGER NOT NULL CHECK (epoch >= 1),
                acquired_ts REAL NOT NULL
            ) WITHOUT ROWID;",
        )
    },
    // 77: overlord no longer closes a ticket because a pull request of it merged (the ticket's session closes it, as
    // the main session may): `tickets.close_after_idle`, that close's idle wait, and `ticket_pr_reads`, the read stamp
    // it compared with the merge, go.
    &|c: &Connection| {
        c.execute_batch(
            "DELETE FROM settings WHERE id = 'tickets.close_after_idle';
             DROP TABLE ticket_pr_reads;",
        )
    },
    // 78: a task's links (docs/design/2026-12-12-task-prs): `task_links` replaces `ticket_prs`, one row per pull request
    // of a task in any repository, with the merge slot carrying it (`slot_no`), its base and its head branch. `pr` may
    // be NULL for a link whose pull request does not exist yet (state `pending`). A pull request is one task's, as
    // `ticket_prs`' key made it; a slot carries one link.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE task_links (
                link_id INTEGER PRIMARY KEY,
                workspace TEXT NOT NULL,
                slug TEXT NOT NULL,
                repo TEXT NOT NULL,
                base TEXT NOT NULL DEFAULT '',
                branch TEXT NOT NULL DEFAULT '',
                pr INTEGER,
                state TEXT NOT NULL CHECK (state IN ('pending','open','merged','closed','refused')),
                head TEXT NOT NULL DEFAULT '',
                how TEXT NOT NULL,
                slot_no INTEGER,
                seen_ts REAL NOT NULL,
                CHECK ((pr IS NULL) = (state = 'pending'))
            );
            CREATE UNIQUE INDEX task_links_pr ON task_links (workspace, repo, pr) WHERE pr IS NOT NULL;
            CREATE UNIQUE INDEX task_links_slot ON task_links (workspace, slot_no) WHERE slot_no IS NOT NULL;
            CREATE INDEX task_links_slug ON task_links (workspace, slug);
            INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
              SELECT p.workspace, p.slug, p.repo,
                     COALESCE((SELECT q.base FROM merge_slot q WHERE q.workspace=p.workspace AND lower(q.repo)=p.repo
                                 AND q.pr=p.pr AND q.slug=p.slug ORDER BY q.slot_no DESC LIMIT 1), ''),
                     p.head_ref, p.pr, p.state, p.how,
                     (SELECT MAX(q.slot_no) FROM merge_slot q WHERE q.workspace=p.workspace AND lower(q.repo)=p.repo
                        AND q.pr=p.pr AND q.slug=p.slug),
                     p.seen_ts
                FROM ticket_prs p;
            DROP TABLE ticket_prs;",
        )
    },
    // 79: every merge slot carries a link (docs/design/2026-12-12-task-prs). An ordered slot with no pull request gets a
    // pending one on its task's branch (`subjects.branch`, else `feat/<slug>`), by which the slots pass attaches the
    // pull request once it opens; a live slot holding a pull request that no link names gets one, open.
    &|c: &Connection| {
        c.execute_batch(
            "INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, how, slot_no, seen_ts)
              SELECT q.workspace, q.slug, lower(q.repo), q.base,
                     COALESCE((SELECT s.branch FROM subjects s WHERE s.workspace=q.workspace AND s.slug=q.slug
                                 AND s.branch IS NOT NULL AND s.branch <> ''), 'feat/' || q.slug),
                     NULL, 'pending', 'merge-slot', q.slot_no, q.ordered_ts
                FROM merge_slot q
               WHERE q.state = 'ordered' AND q.pr IS NULL
                 AND NOT EXISTS (SELECT 1 FROM task_links l WHERE l.workspace=q.workspace AND l.slot_no=q.slot_no);
            INSERT INTO task_links (workspace, slug, repo, base, branch, pr, state, head, how, slot_no, seen_ts)
              SELECT q.workspace, q.slug, lower(q.repo), q.base, '', q.pr, 'open', q.head_sha, 'merge-slot', q.slot_no,
                     q.updated_ts
                FROM merge_slot q
               WHERE q.state IN ('preparing','ready','called','expired') AND q.pr IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM task_links l WHERE l.workspace=q.workspace AND lower(q.repo)=l.repo
                                   AND l.pr=q.pr)
                 AND NOT EXISTS (SELECT 1 FROM task_links l WHERE l.workspace=q.workspace AND l.slot_no=q.slot_no);",
        )
    },
    // 80: the ruled prompts of a session's stack are TOML (`overlord::swarm::prompt_doc`): an override written before,
    // free text, becomes the `[header]` of one, which renders exactly as the whole text did.
    &|c: &Connection| ruled_overrides_as_toml(c),
    // 81: a link's checks (docs/design/2026-12-12-task-prs): `task_link_checks` holds every check GitHub shows on a
    // link's current head, by name, with what it says (`pass|fail|pending`), since when it says it, and the failed
    // step and its log once overlordd read them from GitHub Actions; `merge.ignored-checks` applies when a verdict is read,
    // not here. It replaces the slot's own record of its head's checks (`merge_slot.ci_head`, `ci_red`, `ci_pending`,
    // `ci_red_since`: the red ones of a live slot's current head become `fail` rows; what still ran is read again by
    // the next round) and the ticket's verdict (`subjects.pr_checks`). `task_links.merge_sha` is the commit a merged
    // link merged as. A slot's override (`ci_override_head`, `ci_override_checks`) is its session's decision and stays.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE task_link_checks (
                workspace TEXT NOT NULL,
                link_id INTEGER NOT NULL,
                head TEXT NOT NULL,
                name TEXT NOT NULL,
                state TEXT NOT NULL CHECK (state IN ('pass','fail','pending')),
                url TEXT NOT NULL DEFAULT '',
                since REAL NOT NULL,
                step TEXT,
                log TEXT,
                PRIMARY KEY (workspace, link_id, head, name)
            );
            ALTER TABLE task_links ADD COLUMN merge_sha TEXT;
            INSERT OR IGNORE INTO task_link_checks (workspace, link_id, head, name, state, url, since)
              WITH red AS (
                SELECT q.workspace, l.link_id, q.head_sha, q.ci_red, COALESCE(q.ci_red_since, q.updated_ts) AS since
                  FROM merge_slot q JOIN task_links l ON l.workspace=q.workspace AND l.slot_no=q.slot_no
                 WHERE q.ci_red IS NOT NULL AND json_valid(q.ci_red) AND q.ci_head=q.head_sha
                   AND q.state IN ('preparing','ready','called','expired'))
              SELECT red.workspace, red.link_id, red.head_sha, json_extract(j.value, '$.name'), 'fail',
                     COALESCE(json_extract(j.value, '$.url'), ''), red.since
                FROM red, json_each(red.ci_red) j
               WHERE json_extract(j.value, '$.name') IS NOT NULL;
            ALTER TABLE merge_slot DROP COLUMN ci_head;
            ALTER TABLE merge_slot DROP COLUMN ci_red;
            ALTER TABLE merge_slot DROP COLUMN ci_pending;
            ALTER TABLE merge_slot DROP COLUMN ci_red_since;
            ALTER TABLE subjects DROP COLUMN pr_checks;",
        )
    },
    // 82: `marketplace_tokens`: the Overlord secret (`secrets`, by scope and name, never its value) whose value is the
    // token git sends when omp clones the marketplace of that name (`overlord::plugins::marketplace_token`), and the
    // source it was set for: a marketplace omp now has from another source under the same name never gets it. One row
    // per omp marketplace, global to the host as omp's marketplaces are.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE marketplace_tokens (
                marketplace TEXT NOT NULL PRIMARY KEY,
                scope TEXT NOT NULL CHECK (scope IN ('perso', 'work')),
                name TEXT NOT NULL,
                source TEXT NOT NULL,
                set_ts REAL NOT NULL
            ) WITHOUT ROWID;",
        )
    },
    // 83: a task's pull requests are its links only (docs/design/2026-12-12-task-prs): `subjects.pr_number` and
    // `pr_url` go. A recorded pull request no link names becomes one first, open while its task is, else merged when a
    // merged slot of the task holds it, else closed. A pull request a link already names stays that link's, and one
    // several tasks recorded goes to the newest of them (the first row inserted; OR IGNORE skips the rest).
    &|c: &Connection| {
        c.execute_batch(
            "INSERT OR IGNORE INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
               SELECT r.workspace, r.slug, r.gh_repo, r.pr_number,
                      CASE WHEN r.closed_ts IS NULL THEN 'open'
                           WHEN EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace = r.workspace AND q.slug = r.slug
                                          AND lower(q.repo) = r.gh_repo AND q.pr = r.pr_number
                                          AND q.state = 'merged') THEN 'merged'
                           ELSE 'closed' END,
                      'branch', COALESCE(r.closed_ts, r.created_ts)
                 FROM (SELECT s.workspace, s.slug, s.pr_number, s.closed_ts, s.created_ts,
                              lower(substr(s.pr_url, 20, instr(s.pr_url, '/pull/') - 20)) AS gh_repo
                         FROM subjects s
                        WHERE s.pr_number IS NOT NULL AND s.pr_url LIKE 'https://github.com/%/%/pull/%') r
                ORDER BY r.created_ts DESC, r.slug;
             ALTER TABLE subjects DROP COLUMN pr_number;
             ALTER TABLE subjects DROP COLUMN pr_url;",
        )
    },
    // 84: a link knows its repository by GitHub's id (`task_links.repo_id`, NULL until a read of the repository fills
    // it), so a name GitHub later gives another repository never lets the first one's links block or claim a pull
    // request of the second (`overlord::store::task_links::adopt_repo`). The links and merge rows Les-Sherpas/oh-my-pi
    // had before its name passed to the public fork move first to the name of the deleted repository they belong to
    // (`move_omp_archive`), so the archive's #1 and the fork's #1, recorded in two cases, stay two links. Then links
    // of one pull request spelled in two cases (`ticket_prs` kept the name as read, every reader matches it lowercased)
    // merge into one lowercased row, and a link whose merge slot merged reads merged.
    &|c: &Connection| {
        c.execute_batch("ALTER TABLE task_links ADD COLUMN repo_id INTEGER;")?;
        move_omp_archive(c)?;
        c.execute_batch(
            "CREATE TEMP TABLE link_drop AS
               SELECT d.*, m.keep FROM task_links d JOIN (
                 SELECT link_id, first_value(link_id) OVER (PARTITION BY workspace, lower(repo), pr
                          ORDER BY slot_no IS NULL, repo <> lower(repo), link_id) AS keep
                   FROM task_links WHERE pr IS NOT NULL) m ON m.link_id = d.link_id
                WHERE m.link_id <> m.keep;
             UPDATE OR IGNORE task_link_checks
                SET link_id = (SELECT d.keep FROM link_drop d WHERE d.link_id = task_link_checks.link_id)
              WHERE link_id IN (SELECT link_id FROM link_drop);
             DELETE FROM task_link_checks WHERE link_id IN (SELECT link_id FROM link_drop);
             DELETE FROM task_links WHERE link_id IN (SELECT link_id FROM link_drop);
             UPDATE task_links SET
               branch = CASE WHEN branch <> '' THEN branch ELSE COALESCE((SELECT d.branch FROM link_drop d
                          WHERE d.keep = task_links.link_id AND d.slug = task_links.slug AND d.branch <> ''
                          ORDER BY d.link_id LIMIT 1), '') END,
               base = CASE WHEN base <> '' THEN base ELSE COALESCE((SELECT d.base FROM link_drop d
                        WHERE d.keep = task_links.link_id AND d.slug = task_links.slug AND d.base <> ''
                        ORDER BY d.link_id LIMIT 1), '') END,
               head = CASE WHEN head <> '' THEN head ELSE COALESCE((SELECT d.head FROM link_drop d
                        WHERE d.keep = task_links.link_id AND d.slug = task_links.slug AND d.head <> ''
                        ORDER BY d.link_id LIMIT 1), '') END,
               merge_sha = COALESCE(merge_sha, (SELECT d.merge_sha FROM link_drop d
                             WHERE d.keep = task_links.link_id AND d.slug = task_links.slug AND d.merge_sha IS NOT NULL
                             ORDER BY d.link_id LIMIT 1)),
               state = CASE WHEN EXISTS (SELECT 1 FROM link_drop d WHERE d.keep = task_links.link_id
                                           AND d.slug = task_links.slug AND d.state = 'merged')
                            THEN 'merged' ELSE state END
              WHERE link_id IN (SELECT keep FROM link_drop);
             DROP TABLE link_drop;
             UPDATE task_links SET repo = lower(repo) WHERE repo <> lower(repo);
             UPDATE task_links SET state = 'merged'
              WHERE state = 'open' AND EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace = task_links.workspace
                      AND q.slot_no = task_links.slot_no AND q.pr = task_links.pr AND q.state = 'merged');
             UPDATE task_links SET repo_id = 1492117122 WHERE repo = 'les-sherpas/oh-my-pi' AND pr IS NOT NULL;",
        )
    },
    // 85: the Chantiers plugin (`chantiers@overlord`) no longer defaults its `board` setting to the Les-Sherpas project
    // board 4: a workspace where it already ran (its `plugin_storage` rows) and that never set the board keeps that
    // board as its stored value. A workspace where it never ran, a fresh db included, gets none.
    &|c: &Connection| {
        c.execute_batch(
            "INSERT OR IGNORE INTO settings (workspace, id, value, updated_ts)
               SELECT DISTINCT p.workspace, 'plugin.chantiers@overlord.board', 'Les-Sherpas/4',
                      CAST(strftime('%s', 'now') AS REAL)
                 FROM plugin_storage p JOIN workspaces w ON w.key = p.workspace
                WHERE p.plugin_id = 'chantiers@overlord';",
        )
    },
    // 86: the user's principal is `user`, no longer `loup`: the subject of the passkeys, web sessions and audit rows
    // (`loup`, `web:loup`, `loup:<client>`), and who requested or cancelled an upgrade, in its row, its projector shadow
    // (state and columns) and its facts (`by`, in the column and the body, and the adopted row's). A renamed passkey
    // keeps the user handle it was registered with (`user_handle`, the digest of its old subject; NULL on any other
    // row, whose handle is still its own subject's), so the authenticator still sees one account. A user's client
    // token keeps the kind `loup` for one release, so a rollback to the previous release still reads it: the kind
    // admits `user` beside it, and both read as the user. `janitor_reports`, the TS janitor's table nothing reads since
    // the port, goes.
    &|c: &Connection| {
        rebuild(
            c,
            "client_tokens",
            CLIENT_TOKENS_USER,
            "hash, kind, workspace, session, name, created_ts, last_used_ts, revoked_ts",
        )?;
        c.execute_batch(
            "ALTER TABLE web_passkeys ADD COLUMN user_handle TEXT;
             UPDATE web_passkeys SET subject = 'user', user_handle = '16f5551f-7013-88c6-07a9-a934dd4d9bf1'
              WHERE subject = 'loup';
             UPDATE web_sessions SET subject = 'user' WHERE subject = 'loup';
             UPDATE web_audit SET subject = CASE subject WHEN 'loup' THEN 'user' WHEN 'web:loup' THEN 'web:user'
                                                         ELSE 'user:' || substr(subject, 6) END
              WHERE subject IN ('loup', 'web:loup') OR subject LIKE 'loup:%';
             UPDATE upgrades SET by = 'user' WHERE by = 'loup';
             INSERT INTO projector_token (id) VALUES (1);
             UPDATE upgrade_view_shadow SET state = json_set(state, '$.row.by', 'user')
              WHERE json_valid(state) AND json_extract(state, '$.row.by') = 'loup';
             UPDATE upgrade_view_shadow SET columns = json_set(columns, '$.by', 'user')
              WHERE json_valid(columns) AND json_extract(columns, '$.by') = 'loup';
             DELETE FROM projector_token;
             UPDATE facts SET by = 'user' WHERE by = 'loup';
             UPDATE facts SET body = json_set(body, '$.by', 'user')
              WHERE json_valid(body) AND json_extract(body, '$.by') = 'loup';
             UPDATE facts SET body = json_set(body, '$.row.by', 'user')
              WHERE json_valid(body) AND json_extract(body, '$.row.by') = 'loup';
             DROP TABLE janitor_reports;",
        )
    },
    // 87: a session's prompt is a stack of parts (`overlord::swarm::parts`, docs: the Prompts & Roles study §7-§8),
    // each a shipped part under a workspace's layer: `parts` (the workspace's own parts), `part_blocks` (a header,
    // footer or prose text it wrote), `part_rules` (its edit of a repo rule, or a rule of its own), `role_stacks` (a
    // role's parts once the workspace changed them; none: the shipped stack) and `part_revisions` (one per save). The
    // main session's amendments (`rule_amendments`, dropped) and the overrides of a session prompt (`prompt_overrides`,
    // global) become each workspace's layer, every part rendering exactly as before ([`prompt_layers`]).
    &|c: &Connection| prompt_layers(c),
    // 88: `role_stack_revisions`, one row per save of a role's stack in a workspace (`overlord::swarm::stack`): the
    // stack as set (`includes`, JSON; NULL: back to the shipped one), who set it, and when. A stack's revision is its
    // newest `rev`, 0 before any, which the Prompts API's confirm compares against what its preview showed.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE role_stack_revisions (
                workspace TEXT NOT NULL REFERENCES workspaces(key),
                role TEXT NOT NULL,
                rev INTEGER NOT NULL,
                includes TEXT,
                by TEXT NOT NULL,
                ts REAL NOT NULL,
                PRIMARY KEY (workspace, role, rev)
            );",
        )
    },
    // 89: the shared parts Peers, Delivery basics and Delegate to omp (`overlord::swarm::stack`, the Prompts & Roles
    // study §6.1 and Q7): the rules the binary moved out of the role parts take the workspace's edits of them along
    // ([`shared_parts`]).
    &|c: &Connection| shared_parts(c),
    // 90: `sessions.node`, the node a session runs on (distributed Overlord, `overlord node spawn`), NULL for one that
    // runs on this machine: restore never starts a node's session here, and `node stop` retires it.
    &|c: &Connection| c.execute_batch("ALTER TABLE sessions ADD COLUMN node TEXT;"),
    // 91: a ticket may wait on a node of distributed Overlord coming back (`node:<name>`, docs/design/
    // distributed-overlord plan T10): `waits.kind` admits `node` beside `merged`, `live` and `main`. Every row stays.
    &|c: &Connection| {
        rebuild(
            c,
            "waits",
            WAITS_NODE,
            "workspace, slug, session, kind, target, declared_ts, checked_ts, held_ts, evidence, released_ts, woken_ts",
        )
    },
    // 92: what a ticket asked of placement at its dispatch (`overlord_core::placement::PlacementInputs`, JSON: target,
    // estimate, durable, needed tools; docs/design/distributed-overlord README section 5). NULL: it asked nothing.
    &|c: &Connection| c.execute_batch("ALTER TABLE subjects ADD COLUMN placement TEXT;"),
    // 93: a role's model and effort (`overlord::role_models`): `role_models`, one row per role a workspace set, its
    // `provider/id` and its omp effort level apart (NULL: the main session's). The main session's `workspaces.model`
    // and the stored `reviewers.model`, `orchestrator.model` and `sweeper.model` move there, each `:level` suffix
    // split off into the effort ([`role_models_step`]); `workspaces.model` is dropped.
    &|c: &Connection| role_models_step(c),
    // 94: what the central placed on its nodes survives its restart (`overlord::node::placed::store`, docs/design/
    // distributed-overlord plan T10): `node_placements`, one row per session placed on a node (its node, replica, home,
    // label, last status, a stop in flight, the `seq` of its last event, and its park while the node is silent or
    // revoked); `node_abandoned`, the sessions the user failed while their node slept, until their child is stopped
    // there; `node_frames`, the highest `seq` up to which the central took every frame of a node.
    &|c: &Connection| c.execute_batch(NODE_PLACEMENTS),
    // 95: every live session token whose session has no row any more is revoked: the leaves of the rename that did not
    // carry them (the F2 incident, 15 rows, 7 of them live), which `token_owner` can never resolve again — it proves
    // its session by a `sessions` row, so the agent behind the token is locked out of every verb. A rename carries
    // them now (`overlord::store::sessions::rename_session`), so no new one appears; this converges the installs that
    // already hold them. A session that is merely retired still has its row and keeps its token: that is a deliberate
    // retire, not an orphan, and the token row is history either way (never deleted).
    &|c: &Connection| {
        c.execute_batch(
            "UPDATE client_tokens SET revoked_ts = CAST(strftime('%s', 'now') AS REAL)
              WHERE kind = 'session' AND revoked_ts IS NULL
                AND NOT EXISTS (SELECT 1 FROM sessions s
                                 WHERE s.workspace = client_tokens.workspace AND s.name = client_tokens.session);",
        )
    },
    // 96: `client_tokens` is read by session and workspace (`retire_session_tokens`, and the rename's repair of the
    // table), never by the hash key those readers come in with: `client_tokens_by_session` gives them a range instead
    // of the whole table (5 155 rows live). The index is new, so nothing reads it otherwise, and nothing about it is
    // near a query plan that has to keep working.
    &|c: &Connection| c.execute_batch(CLIENT_TOKENS_BY_SESSION),
    // 97: `sessions_instance` (step 24) widened to every singleton profile ([`SINGLETON_PROFILES`]), so a second live
    // orchestrator, sweeper or triager of a workspace, or a second live reviewer of a slot, fails the insert instead of
    // running beside the first: two children once ran as one workspace's orchestrator, the second started from a store
    // entry whose row the first had renamed away (`overlord::rpc::supervisor`). A `worker` stays out deliberately: many
    // live workers is the point. Rows already sharing an instance are retired first, keeping the greatest
    // `(created_ts, name)` of their instance, so the step cannot fail an install that already has one; the greatest row
    // is retired by nothing (`EXISTS` needs a live greater one), so it survives whatever order the walk takes.
    &|c: &Connection| {
        c.execute_batch(&format!(
            "DROP INDEX IF EXISTS sessions_instance;
             UPDATE sessions AS s SET retired_ts = {NOW_SQL}
              WHERE s.retired_ts IS NULL
                AND s.profile IN {SINGLETON_PROFILES}
                AND EXISTS (SELECT 1 FROM sessions w
                             WHERE w.workspace = s.workspace
                               AND w.profile = s.profile
                               AND COALESCE(w.instance, '') = COALESCE(s.instance, '')
                               AND w.retired_ts IS NULL
                               AND (w.created_ts, w.name) > (s.created_ts, s.name));
             CREATE UNIQUE INDEX sessions_instance ON sessions(workspace, profile, COALESCE(instance, ''))
               WHERE retired_ts IS NULL AND profile IN {SINGLETON_PROFILES};"
        ))
    },
    // 98: `subjects.session` carries the FK to `sessions(workspace, name)` and no child index, so every `sessions`
    // row a statement touches by key makes SQLite's foreign-key check scan the workspace's subjects: a rename pays
    // that scan once per subject, and `owner_of`'s id lookup falls back to the same scan. `subjects_by_session`
    // covers both (`EXPLAIN QUERY PLAN` in the PR). `subjects_by_id` stays: it is the terminal plan of `owner_of`'s
    // id lookup (`overlord::guard::facts`), which the foreign key's plan does not serve.
    // `supervisor_incidents` carries no FK and nothing ever deletes
    // from it, so a session removed while one of its incidents was open leaves its row forever: the rows naming no
    // session go. No FK is added there: three production paths delete a `sessions` row (`reviewer/pool.rs`,
    // `store/sessions.rs`, `swarm/legacy.rs`) and an FK without `ON DELETE` would refuse them, while no notifier
    // would fire for a row whose incident is already cleared and no reader looks at one.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE INDEX subjects_by_session ON subjects(workspace, session);
             DELETE FROM supervisor_incidents
              WHERE NOT EXISTS (SELECT 1 FROM sessions s
                                 WHERE s.workspace = supervisor_incidents.workspace
                                   AND s.name = supervisor_incidents.session);",
        )
    },
    // 99: the daemon's typed event channel across processes (`overlord::daemon::events`): one row per event a
    // producer appended, whatever process it ran in, which overlordd's `events` loop drains each
    // `EVENTS_POLL_SECONDS` and turns into the passes and job firings that event makes due. The rows are the
    // transport and a queue, exactly as `cron_changes` carries a row change: a drained row is deleted.
    // `published_ts` is the producer's own clock.
    &|c: &Connection| c.execute_batch(DAEMON_EVENTS),
    // 100: `repo` is stored lowercased in every table that keys a GitHub repository, so the reads that compare it
    // case-insensitively (`repo=lower(?)`) use the indexes built on it instead of scanning the workspace's rows
    // ([`REPO_SLUGS`]). Six of those tables carry a UNIQUE or PRIMARY KEY naming `repo`, and two spellings of one
    // repository are two rows no such key forbids until both are lowercased, at which point the bare `UPDATE` fails
    // and the step rolls back — so each keeps one row per key first ([`REPO_HEAD_FACTS_DEDUP`] for `merge_head_facts`,
    // [`REPO_KEY_DEDUP`] for the rest). `merge_event` gains the index its 17 readers filter by
    // ([`MERGE_EVENT_SLOT`]), and `sessions` the live-instance lookup the standing profiles read by
    // ([`SESSIONS_LIVE_INSTANCE`]).
    &|c: &Connection| repo_case_step(c),
    // 101: the three indexes the daily retention pass (`overlord::retention`, run by the `artifacts.clean` job) needs to
    // delete by age or by rank without scanning the whole table: `watcher_history` and `web_audit` by `ts` (their
    // windows are ranges), and `memory_docs` by `(workspace, source, ts)`, which serves both the per-workspace session
    // cap's `ORDER BY ts DESC` walk and the sync's prefix lookups.
    &|c: &Connection| c.execute_batch(RETENTION_INDEXES),
    // 102: the constraints the code relies on and the schema did not state (`overlord-db-deep-review`): a main
    // session's profile is a CHECK a NULL cannot pass (`sessions`); a ticket's slug cannot outlive its ticket (six
    // FKs into `subjects`); a dead letter names its job by the integer id it had (`jobs_dead.job_id`); a reserved
    // session name is stored as it is written (`session_names`); a cron's stored fire time is its workspace and its
    // name, not `format!("{key}#{name}")` (`cron_schedule`, `cron_changes`); a fact's body is JSON (`facts`); and a
    // watcher's `session` holds a session file path, so it is `session_file`. Rows that violate a new constraint are
    // repaired by the step: a dangling child of a deleted ticket, a dead letter naming no job, a fact body that is
    // not JSON, a stored fire time for a cron that is gone.
    &|c: &Connection| constraint_gaps_step(c),
    // 103: a head keeps the earlier heads of its pull request whose patch it carries over a clean rebase
    // (`merge_head_facts.clean_rebase_of`, a JSON array of shas): the same patch id, replayed onto the new head's base
    // point without touching what the base changed meanwhile. A verdict counts on those heads alone
    // (`overlord::merge::facts::verdict_heads`); a row read before this step carries none.
    &|c: &Connection| c.execute_batch(HEAD_FACTS_CLEAN_REBASE),
    // 104: delta reviews and the green gate. A review request for a head asked after an approval reviews only what
    // changed since the approved head (`review_requests.delta_from`, that head's sha; NULL for a full review), and keeps
    // why its reviewer turned it into a full review (`fell_back`); a request its reviewer held and that closed with no
    // verdict waits to tell them to drop it (`drop_due`). A verdict keeps which review it closed (`merge_reviews.kind`:
    // `full`, `delta`, or `fallback` for a delta review its reviewer turned into a full one) and the head a delta review
    // started from (`merge_reviews.delta_from`). A link keeps the head its checks were last read on and when
    // that head was first read (`task_links.checks_head`, `checks_head_ts`), so a head read with no check at all is told
    // apart from a head never read: its review is held until its checks are green.
    &|c: &Connection| c.execute_batch(DELTA_REVIEW_AND_GREEN_GATE),
    // 105: a session holds at most one open `tool` ask: a newer one closes the older as `superseded`
    // (`overlord::store::asks::raise_tool_ask`), so `asks.state` admits it. Every open `tool` ask a newer `tool` ask
    // of its session follows is superseded now, as it would have been when that newer one was raised.
    &|c: &Connection| {
        edit_table_sql(
            c,
            "asks",
            "CHECK (state IN ('pending','answered','cancelled','gone'))",
            "CHECK (state IN ('pending','answered','cancelled','gone','superseded'))",
            105,
        )?;
        c.execute_batch(&format!(
            "UPDATE asks SET state = 'superseded', answered_ts = {NOW_SQL}
              WHERE kind = 'tool' AND state = 'pending'
                AND EXISTS (SELECT 1 FROM asks n WHERE n.session = asks.session AND n.kind = 'tool' AND n.id > asks.id);"
        ))
    },
    // 106: CI progress. A link's check keeps whether it waits to start (`task_link_checks.queued`) and GitHub's own
    // start and finish times (`started`, `finished`, epoch seconds); `check_durations` keeps how long each check took to
    // pass on a repository's recent heads, so the panel can tell a running check's usual time
    // (`overlord::store::task_link_checks::usual_seconds`).
    &|c: &Connection| c.execute_batch(CI_PROGRESS),
    // 107: each profile's MCP servers have a default of their own (`overlord::session_access::mcp_default`): a worker
    // and a documentalist start without the servers acting in the user's name, a reviewer, an orchestrator and a
    // sweeper with `lsp` alone. Until now a stored empty `sessions.mcp.<profile>` and an unset one both meant every
    // server, so the empty rows of those five profiles are deleted ([`MCP_DEFAULTS_AND_USER_APPROVALS`]): nothing changed by it before,
    // and they start on their default now. The Lead's empty row stays: its default is every server anyway.
    // `user_approvals` holds the user's approvals of the verbs that act for them (`overlord::approvals`): a call of one
    // by a token (the main session's, a client token, the bearer) is recorded here pending and refused; the user's
    // click in the panel approves or denies it, and an approved one runs once for the same requester and `digest`.
    &|c: &Connection| c.execute_batch(MCP_DEFAULTS_AND_USER_APPROVALS),
    // 108: the web app signs in with Google (`overlord::api::auth::google`), not passkeys: `web_passkeys` and the
    // enrollment flag go. A challenge row of the old ceremonies goes too; a `google` row holds a sign-in's PKCE
    // verifier and redirect under its `state`. The sessions, the audit and the other `web_meta` rows stay: a browser
    // signed in before keeps its session until it ends.
    &|c: &Connection| {
        c.execute_batch(
            "DROP TABLE web_passkeys;
             DELETE FROM web_meta WHERE key = 'enrolled';
             DELETE FROM web_challenges WHERE kind IN ('login', 'register');",
        )
    },
    // 109: the `card` tool's action cards are kept in `asks` too (`overlord::store::asks::raise_card`), their `html`
    // the card as JSON, so `asks.kind` admits `card`.
    &|c: &Connection| {
        edit_table_sql(
            c,
            "asks",
            "CHECK (kind IN ('form','tool'))",
            "CHECK (kind IN ('form','tool','card'))",
            109,
        )
    },
    // 110: the sweeper is gone (step 66 added it). Its sessions, cron row, queued passes, job state, tables, settings,
    // role model, stack and prompt parts go; a running one's child is stopped by the session host once its row is gone.
    // The pins lose the columns only it wrote; a note it closed reads as marked done, and its own failure pin closes.
    &|c: &Connection| {
        c.execute_batch(SWEEPER_GONE)?;
        edit_table_sql(
            c,
            "sessions",
            "'orchestrator','sweeper','documentalist'))",
            "'orchestrator','documentalist'))",
            110,
        )?;
        edit_table_sql(
            c,
            "job_state",
            "'supervisor','janitor','sweeper'))",
            "'supervisor','janitor'))",
            110,
        )?;
        edit_table_sql(
            c,
            "pins",
            "('done','swept','expired',",
            "('done','expired',",
            110,
        )
    },
    // 111: the dashboard's card layout, one row per workspace: the JSON the web app wrote (`overlord::store::dashboard`),
    // each card's cell and size keyed by its ref. It lives here, not in the browser, so every device shows the same grid.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE dashboard_layout (workspace TEXT NOT NULL PRIMARY KEY REFERENCES \"workspaces\"(key) ON DELETE CASCADE, cards TEXT NOT NULL, set_ts REAL NOT NULL) WITHOUT ROWID;",
        )
    },
    // 112: user schedules (`overlord::cron::user`): a `crons` row whose action is `schedule.dispatch`. An agent's add or
    // edit leaves it paused with `proposed_by` naming the session, until the user enables it. `schedule_runs` keeps what
    // each run of one dispatched (its ticket and session) or why it failed, the last 50 per schedule.
    &|c: &Connection| c.execute_batch(USER_SCHEDULES),
    // 113: a task waits on another task (`overlord::store::task_deps`, docs/specs/2026-12-17-agent-idleness.md): one
    // row per (waiter, target) pair, open while `resolved_ts` is null. The open rows are the dependency graph.
    &|c: &Connection| c.execute_batch(TASK_DEPS),
    // 114: what else a stopped task waits on, or why it cannot move (`overlord::store::blockers`): a card per named
    // case, parked hold, refusing rule or broken fact, and the probes a `wait-<name>` card runs, one per name.
    &|c: &Connection| c.execute_batch(BLOCKERS),
    // 115: an ask names the ticket its asker held (`slug`, null for the main session) and why it is urgent (`urgent`).
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE asks ADD COLUMN slug TEXT; ALTER TABLE asks ADD COLUMN urgent TEXT;",
        )
    },
    // 116: `subject_wait` goes (docs/specs/2026-12-17-agent-idleness.md, "`subject_wait` goes"): the open waits of an open
    // ticket become Blockers cards, then `waits` is dropped.
    &|c: &Connection| c.execute_batch(RETIRE_WAITS),
    // 117: a called slot keeps the TTL its call or last extension named (`merge_slot.call_ttl_minutes`), so a land step
    // that restarts the deadline restarts it for that long, not for the workspace default. Null on a slot called before.
    &|c: &Connection| {
        c.execute_batch("ALTER TABLE merge_slot ADD COLUMN call_ttl_minutes INTEGER;")
    },
    // 118: the user's passes past one guard rule for one session (`overlord::guard::rule_grants`), given from a refused
    // call's card: `once` for that exact call (spent by the check it lets through), `minutes` until `expires_ts`,
    // `session` until the session ends. Ended (spent, revoked) rows keep `ended_ts` and `ended_how`.
    &|c: &Connection| c.execute_batch(GUARD_RULE_GRANT),
    // 119: checkable close conditions (`overlord::conditions`). A condition script runs on a token of its own
    // (`client_tokens.kind` `condition`: GET on the public API of one workspace, revoked after the run).
    // A custom condition is reviewed by a pool reviewer before it runs (`probes.state`, its `title`, its `params` as a
    // JSON array, the reviewer's `reasons`); every probe stored before is `pending` again, so it is reviewed against the
    // public API too. The review is a pool request of kind `condition` naming its probe (`review_requests.probe`).
    &conditions_step,
    // 120: a watcher no longer writes a status (`overlord::watcher::state::TicketState`, which refuses unknown keys): a
    // ticket's status is derived from overlord's own facts. Every stored state and history point drops
    // `current_status`, `previous_status` and `waiting_on`.
    &|c: &Connection| c.execute_batch(DROP_WATCHER_STATUS),
    // 121: a link's trunk CI (`overlord::store::task_link_checks::record_trunk`): the checks of the commit it reached the
    // trunk as, by kind: `main` the merge commit's push pipeline on its base, `queue` the merge queue's build of its
    // candidate. One sha per link and kind; a newer sha replaces every row of that kind.
    &|c: &Connection| c.execute_batch(TRUNK_CHECKS),
    // 122: a task link is a Blockers card like the others (`overlord::store::task_deps`): `card_id` is its `B<n>`, drawn
    // from the `blockers` id sequence so a card and a link never share a number, and `outcome` says why it ended, as a
    // card's does. Every link stored before gets its number, oldest first; a link declared again gets a new one.
    &task_dep_cards_step,
    // 123: lenses (`overlord::lenses`): HTML a session sets with `lens set`, shown on the dashboard (`placement`
    // `dashboard`, `session` null) or in one session's chat (`chat`, `session` its name). `body` is drawn until its
    // refresh script (a probe of purpose `lens`, named `lens:<id>`, reviewed like a custom condition) has run, then its
    // last output (`shown`); `template` names the registry entry that renders `body` and each output from fields.
    // `error` is the last failed run's, cleared by a success.
    &|c: &Connection| c.execute_batch(LENSES),
    // 124: the chat messages the user pinned (`overlord::store::message_pins`), one row per (session, entry key), with
    // the text kept as it was said and the lens it carried, if any.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE message_pins (
               workspace TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
               id TEXT NOT NULL,
               session TEXT NOT NULL,
               entry_key TEXT NOT NULL,
               author TEXT NOT NULL,
               said_ts REAL,
               text TEXT NOT NULL,
               lens_id TEXT,
               pinned_ts REAL NOT NULL,
               PRIMARY KEY (workspace, id),
               UNIQUE (workspace, session, entry_key)
             ) WITHOUT ROWID;",
        )
    },
    // 125: the nudges a session was given once on a ticket (`overlord::store::nudges`): the first call a nudge applies
    // to is refused with its advice and recorded here; every later one by that session on that ticket goes through.
    &|c: &Connection| c.execute_batch(NUDGES),
    // 126: custom roles (`overlord::roles`): a ticket role the main session creates at runtime with `role set`, on the
    // user's approval. `roles` holds each workspace's (its placement, `scratch` or `worktree`, its tool groups as a JSON
    // array, whether it uses the vault, its model and prompt); `session_roles` names the custom role a ticket session
    // runs, written before its brief so the brief is the role's prompt. A session's `sessions.profile` stays the
    // built-in its placement runs on (`documentalist` for scratch, `worker` for worktree).
    &|c: &Connection| c.execute_batch(ROLES),
    // 127: a chat lens carries the buttons of the retired `card` tool (`overlord::lenses::store`): `lenses.actions` is
    // their JSON array (`[]` for none), and the asks they raise are kind `lens` (`overlord::store::asks::raise_lens_ask`),
    // not `card`. A card still open when this ran can no longer be answered: it ends `gone`; the rest keep their rows.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE lenses ADD COLUMN actions TEXT NOT NULL DEFAULT '[]';
             UPDATE asks SET state = 'gone' WHERE kind = 'card' AND state = 'pending';",
        )?;
        edit_table_sql(
            c,
            "asks",
            "CHECK (kind IN ('form','tool','card'))",
            "CHECK (kind IN ('form','tool','lens'))",
            127,
        )?;
        c.execute_batch("UPDATE asks SET kind = 'lens' WHERE kind = 'card';")
    },
    // 128: a slot its session holds back (`merge update --hold`, `overlord::merge::auto_ready`): `hold_reason` is why,
    // null when not held. A held slot is never marked ready by overlordd and refuses `ready` until released.
    &|c: &Connection| c.execute_batch("ALTER TABLE merge_slot ADD COLUMN hold_reason TEXT;"),
    // 129: the reviewer pool is gone: an agent reviews its own work and records it on its slot's exact head
    // (`merge_self_reviews`, `overlord::merge::slots::record_self_review`). The pool's verdicts, requests, slot columns,
    // the head facts' clean-rebase carry, its sessions, role rows, settings and Blockers cases go ([`REVIEWER_POOL_GONE`]).
    // `sessions.instance` (a reviewer's slot, a scout's source) goes with it: every standing profile left is one live
    // session per workspace, which `sessions_standing` keeps and `sessions_live_standing` looks up. The orchestrator's
    // spawn backoff, once `reviewers.spawn-backoff-seconds`, keeps its value under its own id; the review rule's
    // `blockers.nudges` goes.
    &|c: &Connection| {
        c.execute_batch(REVIEWER_POOL_GONE)?;
        edit_table_sql(
            c,
            "sessions",
            "'triager','reviewer','orchestrator'",
            "'triager','orchestrator'",
            129,
        )
    },
    // 130: the egress proxy lenses and plugins call external APIs through (`overlord::egress`). `egress_hosts` is each
    // owner's (`lens:<id>`, `plugin:<id>`) calls by host: counts, bytes, the last status, and whether the user revoked
    // the host. `egress_secrets` is each owner's consent to send a secret ref to a host: `pending` while its approval
    // card (`user_approvals`, requester kind `lens` or `plugin`, which this step admits) waits, then `granted` or
    // `denied`. `client_tokens.lens` binds a condition token to the lens whose refresh script it runs, so the script
    // may call that lens's fetch and no other.
    &|c: &Connection| {
        c.execute_batch(EGRESS)?;
        edit_table_sql(
            c,
            "user_approvals",
            "CHECK (requester_kind IN ('session','user','overlordd'))",
            "CHECK (requester_kind IN ('session','user','overlordd','lens','plugin'))",
            130,
        )
    },
    // 131: a ticket's project and the ticket it follows (`overlord::store::projects`). `projects` holds each workspace's
    // projects (the user's word for a grouping of tickets across repositories), keyed by a slug-like `key`, renamed
    // through `title`, closed once by `closed_ts`. `subjects.project` names one of them; `ADD COLUMN` cannot carry the
    // composite reference, so the store checks it (a project is never deleted, only closed). `subjects.follows` is the
    // slug of the ticket a dispatch's `follows` named, kept as text: that ticket may be deleted later.
    &|c: &Connection| c.execute_batch(PROJECTS),
    // 132: questions replace a chat lens's buttons (`overlord::lenses::questions`): a session asks the user only through
    // the templated `question` verb, an ask of kind `question` whose `html` is the question as JSON. Every `lens` ask
    // becomes a `choice` question of its buttons (the default one recommended; an answer's `action` becomes its
    // `choice`), so an open one stays answerable; its lens row takes the `question` template, and `lenses.actions` goes.
    &|c: &Connection| {
        c.execute_batch(LENS_ASKS_TO_QUESTIONS)?;
        edit_table_sql(
            c,
            "asks",
            "CHECK (kind IN ('form','tool','lens'))",
            "CHECK (kind IN ('form','tool','question'))",
            132,
        )?;
        c.execute_batch("UPDATE asks SET kind = 'question' WHERE kind = 'lens';")
    },
    // 133: the Artifacts space (`overlord::lavish::store`): an artifact has a kind, the files it is made of (JSON array of
    // absolute paths, reading order), its project and ticket title (kept once the ticket closes), and the pull request
    // a merged report came from (`owner/repo#n`). `session` becomes nullable: overlordd files a merged report itself.
    // `lavish_key` is only a lavish artifact's. Existing rows are lavish artifacts whose one file is `file`.
    &|c: &Connection| c.execute_batch(ARTIFACT_KINDS),
    // 134: the Artifacts space replaces Keep in mind. An open document pin becomes an artifact (a report when its file is
    // under the state dir's `docs/`, where a merged report was copied), an open note of the main session a `done`
    // question of that session (its chat lens beside it), except the two stale upgrade notes; job and artifact pins go.
    // `pins` is dropped with its indexes.
    &pins_become_artifacts_and_questions,
    // 135: a custom role's vault use becomes the providers it uses (`overlord::roles`): `vault_providers`, a JSON array
    // of `1password` and `bitwarden`, replaces `vault`; a role that used the vault uses both, one that did not none.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE roles ADD COLUMN vault_providers TEXT NOT NULL DEFAULT '[]';
             UPDATE roles SET vault_providers = '[\"1password\",\"bitwarden\"]' WHERE vault = 1;
             ALTER TABLE roles DROP COLUMN vault;",
        )
    },
    // 136: a force push to a protected branch becomes the user's choice too (`guard.push-force`). Under its `ask` mode
    // the main session, on the user's word, gives a session a yes to force-push one branch, stored in
    // `protected_force_push_grant` (one row per repository, branch and session, spent by the force push it lets
    // through), with the old and new tips the request named, when it named them. Its requests, yeses, ends and every
    // force push land in `protected_push_event`, as plain pushes do.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE protected_force_push_grant (
                workspace TEXT NOT NULL,
                repo TEXT NOT NULL,
                branch TEXT NOT NULL,
                session TEXT NOT NULL,
                granted_by TEXT NOT NULL,
                granted_ts REAL NOT NULL,
                old_sha TEXT,
                new_sha TEXT,
                PRIMARY KEY (workspace, repo, branch, session)
            ) WITHOUT ROWID;",
        )
    },
    // 137: a wait card whose condition cannot fire now (`overlord::idleness::engine::turn_wait_will_not_fire`): a
    // `session-turn-started` card on a session that is idle with nothing due to wake it. `will_not_fire` is the reason
    // the card shows, null while the card can fire; its holder is told once, when it turns non-null.
    &|c: &Connection| c.execute_batch("ALTER TABLE blockers ADD COLUMN will_not_fire TEXT;"),
    // 138: the `session-turn-started` wait is removed (`remove-turn-started-wait`): a message already wakes a waiting
    // session, so it is no card. Clear every open one as a hand clear (`cleared_by = 'migration'`, so autoclose keeps
    // the ticket open until its holder takes a turn and overlord::idleness::engine tells the holder once), with an
    // outcome naming the removal, then drop the now-dead `will_not_fire` column step 137 added (its only writer was the
    // removed turn-wait pass).
    &|c: &Connection| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        c.execute(
            "UPDATE blockers
                SET cleared_ts = ?1, cleared_by = 'migration',
                    outcome = 'the session-turn-started wait was removed: a message wakes you, so end your turn'
              WHERE name = 'probe:session-turn-started' AND cleared_ts IS NULL",
            rusqlite::params![now],
        )?;
        c.execute_batch("ALTER TABLE blockers DROP COLUMN will_not_fire;")
    },
    // 139: a lens carries controls again (`overlord::lenses::actions`): `lenses.actions` is a JSON array of buttons,
    // radio groups, selects, checkboxes and sliders the host draws under it, `[]` for a lens that only shows. Step 132's
    // question rows stay as they are: a question keeps its `asks` row and answers through it, and an old question lens
    // keeps its `question` template.
    &|c: &Connection| {
        c.execute_batch("ALTER TABLE lenses ADD COLUMN actions TEXT NOT NULL DEFAULT '[]';")
    },
    // 140: the supervisor's stall answers (`overlord::supervisor::stalls`): `supervisor_pushes.kind` admits `relaunch` (a
    // dead holder relaunched: what bounds the next relaunch), `wait-audit` (a timeout wait cleared on a red fact) and
    // `undelivered` (a merged ticket's red push pipeline told); `task_link_trunk_checks.step` keeps a red trunk check's
    // failed step once the post-merge watch read it.
    &|c: &Connection| {
        edit_table_sql(
            c,
            "supervisor_pushes",
            "'ship','blocked','stalled','stalled-again','ci-red'))",
            "'ship','blocked','stalled','stalled-again','ci-red','relaunch','wait-audit','undelivered'))",
            140,
        )?;
        c.execute_batch("ALTER TABLE task_link_trunk_checks ADD COLUMN step TEXT;")
    },
    // 141: overlordd reviews every head of an attached slot itself (`overlord::merge::head_review`): one row per head
    // seen, keyed by its sha. `waiting` until its debounce ends, `queued` once its `merge.review` job is in `jobs`
    // (`job_id`), `running` while omp's reviewer runs on it; it ends `done` (its verdict recorded in
    // `merge_self_reviews` as session `overlord`), `superseded` (a newer head came), `covered` (a self-review was
    // recorded on the head by hand), `carried` (an earlier head with the same patch id was reviewed clean), `failed`
    // (its job died) or `skipped` (too large to review). `report` is the reviewer's JSON, `error` why it failed or was
    // skipped.
    &|c: &Connection| c.execute_batch(MERGE_HEAD_REVIEWS_TABLE),
    // 142: give each indexed transcript path an opaque id, preserving attributable chunks and their vectors.
    &memory_file_identities,
    // 143: keep slot numbers unique over the lifetime of a workspace, not just among its remaining slot rows.
    &merge_slot_numbers,
    // 144: distinguish a ticket's incarnation and each successive holder assignment.
    &ticket_assignments,
    // 145: distinguish consecutive pending-start checkpoints even when their brief and timestamp repeat.
    &ticket_start_revision,
    // 146: record new manual task-link wake decisions; old terminal links were not queued.
    &task_link_wakes,
    // 147: provider-refusal turns already shown or dismissed, even if the original ticket is deleted.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE provider_refusal_turns (
                workspace TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
                session TEXT NOT NULL,
                entry TEXT NOT NULL,
                occurred_ts REAL NOT NULL,
                PRIMARY KEY (workspace, session, entry, occurred_ts)
             ) WITHOUT ROWID;",
        )
    },
    // 148: live model choices already know the exact provider/id; their configured effort is not part of that id.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE sessions ADD COLUMN model_effort TEXT;
             ALTER TABLE sessions ADD COLUMN model_exact INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE model_overrides ADD COLUMN back_effort TEXT;",
        )
    },
    // 149: track main-session handoffs, their wake assignment, and the explicit close that assignment owes.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE asks ADD COLUMN handoff_incarnation INTEGER;
             ALTER TABLE asks ADD COLUMN handoff_sent_ts REAL;
             ALTER TABLE asks ADD COLUMN handoff_epoch INTEGER;
             ALTER TABLE asks ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE asks ADD COLUMN handoff_wake_accepted_ts REAL;
             -- Old clients may have queued an answer to a version that used this same numeric id. Retire
             -- every mutable pending question id before serving the first snapshot with immutable ids.
             CREATE TEMP TABLE handoff_legacy_question_ids AS
               SELECT id FROM asks WHERE kind='question' AND state='pending';
             UPDATE asks SET state='superseded' WHERE id IN (SELECT id FROM handoff_legacy_question_ids);
             INSERT INTO asks (session, pid, request, html, created_ts, kind, slug, urgent)
               SELECT session, pid, request, html, created_ts, kind, slug, urgent
               FROM asks WHERE id IN (SELECT id FROM handoff_legacy_question_ids) ORDER BY id;
             DROP TABLE handoff_legacy_question_ids;
             ALTER TABLE blockers ADD COLUMN tracked_probe_wake INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE blockers ADD COLUMN managed_clear_epoch INTEGER;
             ALTER TABLE blockers ADD COLUMN woken_incarnation INTEGER;
             ALTER TABLE blockers ADD COLUMN woken_epoch INTEGER;
             ALTER TABLE ticket_assignments ADD COLUMN handoff_close_epoch INTEGER;
             -- Old session names were overwritten on rename. Where neither current roles nor a user attribution
             -- establish an ordinary probe, track its next wake conservatively. Never backfill any past clear.
             UPDATE blockers SET tracked_probe_wake=1
               WHERE cleared_ts IS NULL AND kind IN ('wait','parked') AND name LIKE 'probe:%'
                 AND (
                   EXISTS (SELECT 1 FROM sessions s WHERE s.workspace=blockers.workspace AND s.main=1
                           AND s.name IN (blockers.raised_by, blockers.owner))
                   OR (raised_by<>'the user' AND NOT EXISTS (
                      SELECT 1 FROM sessions s WHERE s.workspace=blockers.workspace AND s.name=blockers.raised_by
                        AND s.created_ts<=blockers.raised_ts))
                   OR (owner IS NOT NULL AND owner<>'user' AND NOT EXISTS (
                      SELECT 1 FROM sessions s WHERE s.workspace=blockers.workspace AND s.name=blockers.owner
                        AND s.created_ts<=blockers.raised_ts))
                 );
             CREATE INDEX asks_handoff ON asks(handoff_incarnation, state, answered_ts)
               WHERE handoff_incarnation IS NOT NULL;
             CREATE VIEW unconfirmed_handoff_wakes AS
               SELECT i.workspace, i.slug, i.incarnation, i.epoch, a.id AS ask_id, a.answered_ts AS failed_at
                 FROM asks a JOIN ticket_assignments i
                   ON i.incarnation=a.handoff_incarnation AND i.epoch=a.handoff_epoch
                 JOIN subjects t ON t.workspace=i.workspace AND t.slug=i.slug
                WHERE t.closed_ts IS NULL AND a.answered_ts IS NOT NULL
                  AND a.handoff_sent_ts IS NOT NULL AND a.handoff_wake_accepted_ts IS NULL;",
        )
    },
    // 150: a temporary override can return to an exact ID with a literal effort-looking suffix.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE model_overrides ADD COLUMN back_exact INTEGER NOT NULL DEFAULT 0;",
        )
    },
    // 151: a picked model retains its exact ID and effort alongside the legacy setting text.
    &|c: &Connection| c.execute_batch("ALTER TABLE settings ADD COLUMN model_choice TEXT;"),
    // 152: a role's picker choice stays exact even without an explicit effort or a current catalog match.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE role_models ADD COLUMN model_exact INTEGER NOT NULL DEFAULT 0;",
        )
    },
    // 153: a send that may have started can invalidate a watchdog sample of its destination, not a successor's.
    &wait_wake_observations,
    // 154: stream open workspace tasks and attest Main samples recorded by the existing post-merge reader.
    &atlas_read_observations,
    // 155: execution authority, journal and claims survive the tickets and workspaces that created them.
    &|c: &Connection| {
        c.execute_batch(
            "CREATE TABLE merge_execution_lanes (
                id INTEGER PRIMARY KEY,
                forge TEXT NOT NULL,
                repo INTEGER NOT NULL,
                target TEXT NOT NULL,
                record TEXT NOT NULL,
                UNIQUE (forge, repo, target)
             );
             CREATE TABLE merge_execution_operations (
                forge TEXT NOT NULL,
                repo INTEGER NOT NULL,
                operation_id TEXT NOT NULL,
                target TEXT NOT NULL,
                record TEXT NOT NULL,
                PRIMARY KEY (forge, repo, operation_id)
             ) WITHOUT ROWID;
             CREATE INDEX merge_execution_operations_lane
               ON merge_execution_operations (forge, repo, target, operation_id);
             CREATE TABLE merge_execution_groups (
                forge TEXT NOT NULL,
                repo INTEGER NOT NULL,
                group_id TEXT NOT NULL,
                target TEXT NOT NULL,
                record TEXT NOT NULL,
                PRIMARY KEY (forge, repo, group_id)
             ) WITHOUT ROWID;
             CREATE TABLE merge_execution_legacy_effects (
                id INTEGER PRIMARY KEY,
                forge TEXT NOT NULL,
                repo INTEGER NOT NULL,
                target TEXT NOT NULL,
                workspace TEXT NOT NULL,
                slot INTEGER NOT NULL,
                pr INTEGER NOT NULL,
                head TEXT NOT NULL,
                effect TEXT NOT NULL,
                sent_at REAL NOT NULL,
                legacy_reply INTEGER NOT NULL DEFAULT 0 CHECK (legacy_reply IN (0,1))
             );
             CREATE INDEX merge_execution_legacy_effects_lane
                ON merge_execution_legacy_effects (forge, repo, target, id DESC);
             CREATE TABLE merge_execution_claims (
                forge TEXT NOT NULL,
                identity TEXT NOT NULL,
                record TEXT NOT NULL,
                PRIMARY KEY (forge, identity)
             ) WITHOUT ROWID;",
        )
    },
    // 156: immutable compatibility effects reserve a single send; a PR has at most one label owner.
    &|c: &Connection| {
        c.execute_batch(
            "ALTER TABLE merge_execution_legacy_effects ADD COLUMN pr_node TEXT;
             ALTER TABLE merge_execution_legacy_effects ADD COLUMN label TEXT;
             ALTER TABLE merge_execution_legacy_effects ADD COLUMN label_id TEXT;
             ALTER TABLE merge_execution_legacy_effects ADD COLUMN offer_id INTEGER;
             ALTER TABLE merge_execution_legacy_effects ADD COLUMN retired INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE merge_execution_legacy_effects ADD COLUMN reply_value TEXT;
             ALTER TABLE merge_execution_legacy_effects ADD COLUMN projected INTEGER NOT NULL DEFAULT 0;
             CREATE UNIQUE INDEX merge_execution_legacy_label_owner
                ON merge_execution_legacy_effects(forge, repo, pr)
                WHERE label_id IS NOT NULL AND offer_id IS NULL AND retired=0;
             CREATE UNIQUE INDEX merge_execution_legacy_withdrawal
                ON merge_execution_legacy_effects(offer_id) WHERE offer_id IS NOT NULL;
             CREATE UNIQUE INDEX merge_execution_legacy_direct
                ON merge_execution_legacy_effects(forge, repo, pr, effect,
                   CASE WHEN effect='\"close_member\"' THEN '' ELSE head END)
                WHERE pr_node IS NOT NULL AND label_id IS NULL;
             CREATE INDEX merge_execution_legacy_projection
                ON merge_execution_legacy_effects(workspace, id)
                WHERE reply_value IS NOT NULL AND projected=0;",
        )
    },
    // 157: Overlord merges by normal pull request only, with no merge queue of its own (`overlord::merge`). A link's
    // trunk CI of kind `queue` (the merge queue's build) is no kind any more, and an execution lane recorded under the
    // removed owner cannot be read back: both rows go, and the next pass reads the lane's pull requests afresh.
    &|c: &Connection| {
        c.execute_batch(
            "DELETE FROM task_link_trunk_checks WHERE kind='queue';
             DELETE FROM merge_execution_lanes WHERE record LIKE '%\"ecluse\"%';",
        )
    },
];

fn atlas_read_observations(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE INDEX subjects_open_by_slug ON subjects(workspace, slug) WHERE closed_ts IS NULL;
         CREATE TABLE task_link_main_observations (
             workspace TEXT NOT NULL,
             link_id INTEGER NOT NULL REFERENCES task_links(link_id) ON DELETE CASCADE,
             incarnation INTEGER NOT NULL,
             repo TEXT NOT NULL,
             repo_id INTEGER NOT NULL,
             pr INTEGER NOT NULL,
             base TEXT NOT NULL,
             slot_no INTEGER NOT NULL,
             merge_sha TEXT NOT NULL,
             sample_key TEXT NOT NULL,
             PRIMARY KEY (workspace, link_id)
         );
         CREATE TRIGGER main_observation_check_insert AFTER INSERT ON task_link_trunk_checks
         WHEN NEW.kind = 'main' BEGIN
             DELETE FROM task_link_main_observations WHERE workspace=NEW.workspace AND link_id=NEW.link_id;
         END;
         CREATE TRIGGER main_observation_check_delete AFTER DELETE ON task_link_trunk_checks
         WHEN OLD.kind = 'main' BEGIN
             DELETE FROM task_link_main_observations WHERE workspace=OLD.workspace AND link_id=OLD.link_id;
         END;
         CREATE TRIGGER main_observation_check_update
         AFTER UPDATE OF workspace, link_id, kind, sha, name, state, url, since, queued, started, finished, step
         ON task_link_trunk_checks WHEN OLD.kind = 'main' OR NEW.kind = 'main' BEGIN
             DELETE FROM task_link_main_observations
              WHERE (OLD.kind='main' AND workspace=OLD.workspace AND link_id=OLD.link_id)
                 OR (NEW.kind='main' AND workspace=NEW.workspace AND link_id=NEW.link_id);
         END;",
    )
}

fn wait_wake_observations(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "ALTER TABLE task_link_wakes ADD COLUMN observe_route INTEGER;
         ALTER TABLE task_link_wakes ADD COLUMN observe_until REAL;
         CREATE INDEX wait_wake_session ON task_link_wakes(workspace, session);
         CREATE TABLE session_route_generations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            workspace TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
            session TEXT NOT NULL,
            UNIQUE (workspace, session)
         );
         INSERT INTO session_route_generations (workspace, session) SELECT workspace, name FROM sessions;
         CREATE TRIGGER wait_wake_route_insert AFTER INSERT ON sessions BEGIN
           DELETE FROM session_route_generations WHERE workspace=NEW.workspace AND session=NEW.name;
           INSERT INTO session_route_generations (workspace, session) VALUES (NEW.workspace, NEW.name);
         END;
         CREATE TRIGGER wait_wake_route_delete AFTER DELETE ON sessions BEGIN
           DELETE FROM session_route_generations WHERE workspace=OLD.workspace AND session=OLD.name;
         END;
         CREATE TRIGGER wait_wake_route_move AFTER UPDATE OF workspace, name, pane, home, node, retired_ts ON sessions
           WHEN OLD.workspace IS NOT NEW.workspace OR OLD.name IS NOT NEW.name OR OLD.pane IS NOT NEW.pane
             OR OLD.home IS NOT NEW.home OR OLD.node IS NOT NEW.node
             OR OLD.retired_ts IS NOT NEW.retired_ts BEGIN
           DELETE FROM session_route_generations
             WHERE (workspace=OLD.workspace AND session=OLD.name)
                OR (workspace=NEW.workspace AND session=NEW.name);
           INSERT INTO session_route_generations (workspace, session) VALUES (NEW.workspace, NEW.name);
         END;",
    )
}

fn task_link_wakes(c: &Connection) -> rusqlite::Result<()> {
    // NULL generation is the historic/automatic wake timestamp. Manual stamps outlive the compact outbox receipt.
    c.execute_batch(
        "ALTER TABLE task_deps ADD COLUMN woken_incarnation INTEGER;
         ALTER TABLE task_deps ADD COLUMN woken_epoch INTEGER;
         CREATE TABLE task_link_wakes (
            card_id INTEGER PRIMARY KEY,
            workspace TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
            slug TEXT NOT NULL,
            incarnation INTEGER NOT NULL,
            epoch INTEGER NOT NULL,
            session TEXT NOT NULL,
            state TEXT NOT NULL,
            deadline REAL,
            text TEXT,
            terminal_ts REAL,
            CHECK ((state IN ('pending', 'claimed') AND deadline IS NOT NULL AND text IS NOT NULL
                      AND terminal_ts IS NULL)
                   OR (state IN ('accepted', 'unconfirmed', 'ineligible', 'expired') AND deadline IS NULL
                      AND text IS NULL AND terminal_ts IS NOT NULL))
         );
         CREATE INDEX task_link_wakes_pending ON task_link_wakes(card_id) WHERE state='pending';
         CREATE INDEX task_link_wakes_deadline ON task_link_wakes(deadline) WHERE deadline IS NOT NULL;
         CREATE INDEX task_link_wakes_terminal ON task_link_wakes(terminal_ts) WHERE terminal_ts IS NOT NULL;
         CREATE INDEX task_link_wakes_hold ON task_link_wakes(workspace, slug) WHERE deadline IS NOT NULL;",
    )
}

/// Count checkpoint writes, not just value changes: a writer with the same brief or clock value still replaces the
/// checkpoint. The existing assignment row's incarnation distinguishes new or replaced subjects.
fn ticket_start_revision(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "ALTER TABLE ticket_assignments ADD COLUMN start_revision INTEGER NOT NULL DEFAULT 0
            CHECK (typeof(start_revision) = 'integer' AND start_revision >= 0);
         CREATE TRIGGER ticket_start_revision AFTER UPDATE OF pending_brief, started_ts ON subjects BEGIN
           UPDATE ticket_assignments
           SET start_revision=CASE WHEN start_revision=9223372036854775807
                     THEN RAISE(ABORT, 'ticket start revision exhausted') ELSE start_revision+1 END
           WHERE workspace=NEW.workspace AND slug=NEW.slug;
         END;",
    )
}

/// Keep the token beside the ticket, but maintain it at the subject write boundary so an already-open predecessor
/// connection also changes it. An epoch is an invalidation token, not a count of reassign commands: one command
/// can leave the old session before joining the new one. It says nothing about which host process runs that session.
fn ticket_assignments(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE ticket_assignments (
            incarnation INTEGER PRIMARY KEY AUTOINCREMENT,
            workspace TEXT NOT NULL,
            slug TEXT NOT NULL,
            epoch INTEGER NOT NULL DEFAULT 0 CHECK (typeof(epoch) = 'integer' AND epoch >= 0),
            UNIQUE (workspace, slug),
            FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
         );
         INSERT INTO ticket_assignments (workspace, slug) SELECT workspace, slug FROM subjects;
         CREATE TRIGGER ticket_assignment_insert_key BEFORE INSERT ON subjects
           WHEN NEW.id IS NOT NULL AND EXISTS (
             SELECT 1 FROM subjects WHERE workspace=NEW.workspace AND id=NEW.id AND slug<>NEW.slug
           ) BEGIN
           -- REPLACE via subjects_by_id would delete a different ticket without necessarily running a DELETE trigger.
           SELECT RAISE(ABORT, 'ticket id already belongs to another slug');
         END;
         CREATE TRIGGER ticket_assignment_insert AFTER INSERT ON subjects BEGIN
           -- A same-slug REPLACE can skip the DELETE trigger when recursive_triggers is off.
           DELETE FROM ticket_assignments WHERE workspace=NEW.workspace AND slug=NEW.slug;
           INSERT INTO ticket_assignments (workspace, slug) VALUES (NEW.workspace, NEW.slug);
         END;
         CREATE TRIGGER ticket_assignment_delete AFTER DELETE ON subjects BEGIN
           DELETE FROM ticket_assignments WHERE workspace=OLD.workspace AND slug=OLD.slug;
         END;
         CREATE TRIGGER ticket_assignment_update_key BEFORE UPDATE OF workspace, slug, id ON subjects BEGIN
           SELECT RAISE(ABORT, 'ticket workspace and slug cannot change')
             WHERE OLD.workspace IS NOT NEW.workspace OR OLD.slug IS NOT NEW.slug;
           SELECT RAISE(ABORT, 'ticket id already belongs to another slug')
             WHERE OLD.id IS NOT NEW.id AND NEW.id IS NOT NULL AND EXISTS (
               SELECT 1 FROM subjects WHERE workspace=NEW.workspace AND id=NEW.id AND slug<>NEW.slug
             );
         END;
         CREATE TRIGGER ticket_assignment_edit AFTER UPDATE OF session ON subjects
           WHEN OLD.session IS NOT NEW.session BEGIN
           UPDATE ticket_assignments
           SET epoch=CASE WHEN epoch=9223372036854775807
                     THEN RAISE(ABORT, 'ticket assignment epoch exhausted') ELSE epoch+1 END
           WHERE workspace=NEW.workspace AND slug=NEW.slug;
         END;",
    )
}

/// Reserve known identities even if the slot row is gone. Keep this at the INSERT boundary: the previous
/// binary can still write after an upgrade, but a MAX+1 that would reuse a number must fail, not rebind it.
fn merge_slot_numbers(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE merge_slot_numbers (
            workspace TEXT PRIMARY KEY REFERENCES workspaces(key) ON DELETE CASCADE,
            last_no INTEGER NOT NULL CHECK (typeof(last_no)='integer' AND last_no > 0)
         ) WITHOUT ROWID;
         INSERT INTO merge_slot_numbers (workspace, last_no)
         WITH known(workspace, slot_no) AS (
           SELECT workspace, slot_no FROM merge_slot
           UNION ALL SELECT workspace, slot_no FROM merge_event
           UNION ALL SELECT workspace, slot_no FROM merge_train
           UNION ALL SELECT workspace, slot_no FROM merge_train_member
           UNION ALL SELECT workspace, slot_no FROM merge_head_reviews
           UNION ALL SELECT workspace, slot_no FROM task_links
           UNION ALL
           SELECT s.workspace, MAX(j.value) FROM merge_slot s,
             json_each(CASE WHEN json_valid(s.depends) THEN
               CASE WHEN json_type(s.depends)='array' THEN s.depends ELSE '[]' END ELSE '[]' END) j
             GROUP BY s.workspace, s.slot_no
             HAVING MIN(j.type='integer' AND typeof(j.value)='integer')=1
         )
         SELECT k.workspace, MAX(k.slot_no) FROM known k JOIN workspaces w ON w.key=k.workspace
         WHERE typeof(k.slot_no)='integer' AND k.slot_no > 0 GROUP BY k.workspace;
         CREATE TRIGGER merge_slot_number_reserved AFTER INSERT ON merge_slot BEGIN
           SELECT RAISE(ABORT, 'merge slot number has already been reserved')
             WHERE NEW.slot_no <= COALESCE(
               (SELECT last_no FROM merge_slot_numbers WHERE workspace=NEW.workspace), 0
             );
           INSERT INTO merge_slot_numbers (workspace, last_no) VALUES (NEW.workspace, NEW.slot_no)
             ON CONFLICT(workspace) DO UPDATE SET last_no=excluded.last_no;
         END;",
    )
}

/// Keep cursor SQL compatible with the installed predecessor, which writes only `size, mtime` and
/// deletes by `(workspace, path)`. A basename shared by paths does not identify its chunks' owner.
fn memory_file_identities(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE new_memory_files (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            workspace TEXT NOT NULL REFERENCES workspaces(key),
            path TEXT NOT NULL,
            size INTEGER NOT NULL,
            mtime REAL NOT NULL,
            qualified INTEGER NOT NULL DEFAULT 0 CHECK (qualified IN (0, 1)),
            UNIQUE (workspace, path)
         );
         INSERT INTO new_memory_files (workspace, path, size, mtime)
           SELECT workspace, path, size, mtime FROM memory_files ORDER BY workspace, path;
         DROP TABLE memory_files;
         ALTER TABLE new_memory_files RENAME TO memory_files;
         CREATE TRIGGER memory_files_stamp_changed AFTER UPDATE OF size, mtime ON memory_files
           WHEN NEW.qualified = 1 BEGIN
             UPDATE memory_files SET qualified=0 WHERE id=NEW.id;
           END;
         CREATE TRIGGER memory_files_removed AFTER DELETE ON memory_files BEGIN
           DELETE FROM memory_docs WHERE workspace=OLD.workspace AND source='session'
             AND ref>=('@' || OLD.id || '/') AND ref<('@' || OLD.id || '0');
         END;
         CREATE INDEX memory_docs_legacy_candidates ON memory_docs (workspace, ref)
           WHERE source='session' AND instr(ref, '/')=0;
         CREATE VIEW memory_legacy_session_docs AS
           WITH labels AS (
             SELECT id, workspace, ref, rtrim(ref, '0123456789#') AS prefix
             FROM memory_docs WHERE source='session' AND instr(ref, '/')=0
           ), suffixes AS (
             SELECT id, workspace, ref, substr(prefix, 1, length(prefix)-1) AS name,
                    substr(ref, length(prefix)+1) AS suffix
             FROM labels WHERE length(prefix)>1 AND substr(prefix, -1)=':'
           ), parts AS (
             SELECT id, workspace, ref, name, substr(suffix, 1, instr(suffix, '#')-1) AS line,
                    substr(suffix, instr(suffix, '#')+1) AS chunk
             FROM suffixes WHERE instr(suffix, '#')>0
           )
           SELECT id, workspace, ref, name FROM parts
           WHERE line GLOB '[1-9]*' AND line NOT GLOB '*[^0-9]*'
             AND (chunk='0' OR (chunk GLOB '[1-9]*' AND chunk NOT GLOB '*[^0-9]*'));",
    )?;

    // The old first read wrote docs before its cursor. Include registered paths even when
    // there's no cursor, without opening files or guessing from their basename alone.
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut stmt = c.prepare(
        "SELECT workspace, path, id FROM memory_files
         UNION ALL
         SELECT s.workspace, s.session_file, NULL FROM sessions s
         WHERE s.session_file IS NOT NULL AND NOT EXISTS (
           SELECT 1 FROM memory_files f WHERE f.workspace=s.workspace AND f.path=s.session_file
         ) GROUP BY s.workspace, s.session_file",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
        ))
    })?;
    for row in rows {
        let (workspace, path, id) = row?;
        if let Some(name) = std::path::Path::new(&path)
            .file_name()
            .and_then(|n| n.to_str())
        {
            groups
                .entry((workspace, name.to_owned()))
                .or_default()
                .push((path, id));
        }
    }

    let mut legacy = BTreeMap::<_, Vec<_>>::new();
    let mut stmt = c.prepare("SELECT workspace, name, id FROM memory_legacy_session_docs")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
            r.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (group, id) = row?;
        legacy.entry(group).or_default().push(id);
    }

    let mut reserve = c.prepare(
        "INSERT INTO memory_files (workspace, path, size, mtime) VALUES (?, ?, 0, 0) RETURNING id",
    )?;
    let mut qualify =
        c.prepare("UPDATE memory_docs SET ref='@' || ?1 || '/' || ref WHERE id=?2")?;
    let mut mark = c.prepare("UPDATE memory_files SET qualified=1 WHERE id=?")?;
    for (group, paths) in groups {
        let docs = legacy.remove(&group);
        let (workspace, _) = group;
        if let [(path, id)] = paths.as_slice() {
            let id = match id {
                Some(id) => {
                    mark.execute([id])?;
                    *id
                }
                None if docs.is_some() => reserve.query_row([&workspace, path], |r| r.get(0))?,
                None => continue,
            };
            for doc in docs.into_iter().flatten() {
                qualify.execute([id, doc])?;
            }
        } else if docs.is_some() {
            for (path, id) in paths {
                if id.is_none() {
                    reserve.query_row([&workspace, &path], |r| r.get::<_, i64>(0))?;
                }
            }
        }
    }
    Ok(())
}

/// Step 141's table ([`MIGRATIONS`]' comment).
pub const MERGE_HEAD_REVIEWS_TABLE: &str = "CREATE TABLE merge_head_reviews (
      id INTEGER PRIMARY KEY,
      workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
      repo TEXT NOT NULL, pr INTEGER NOT NULL, sha TEXT NOT NULL,
      slot_no INTEGER NOT NULL,
      state TEXT NOT NULL CHECK (state IN
        ('waiting','queued','running','done','superseded','covered','carried','failed','skipped')),
      due_ts REAL NOT NULL,
      job_id INTEGER,
      findings INTEGER CHECK (findings >= 0),
      report TEXT,
      error TEXT,
      queued_ts REAL NOT NULL,
      started_ts REAL,
      ended_ts REAL,
      UNIQUE (workspace, repo, pr, sha)
    );
    CREATE INDEX merge_head_reviews_live ON merge_head_reviews (workspace, state)
      WHERE state IN ('waiting','queued','running');";

/// A note that ended with its upgrade: the server upgrade to these versions was done by hand long ago.
const STALE_UPGRADE_NOTES: [&str; 2] = [
    "Upgrade the server to Overlord 13.7.0",
    "Upgrade the server to Overlord 13.9.0",
];

/// An open main-session note pin as step 134 reads it: workspace, id, title, text, links, cmd, created.
type OpenNote = (String, String, String, String, String, Option<String>, f64);

/// Lowercase RFC 4648 base32 of five random bytes: the eight characters of an `art-` id.
fn base32_id(bytes: [u8; 5]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let word = bytes.iter().fold(0_u64, |w, b| (w << 8) | u64::from(*b));
    (0..8)
        .map(|i| {
            let index = usize::try_from((word >> (35 - 5 * i)) & 31).unwrap_or(0);
            char::from(ALPHABET.get(index).copied().unwrap_or(b'a'))
        })
        .collect()
}

/// `owner/repo#n` of the first GitHub pull request link in `links` (a JSON array of URLs).
fn pull_ref(links: &str) -> Option<String> {
    let links: Vec<String> = serde_json::from_str(links).ok()?;
    links.iter().find_map(|link| {
        let rest = link.strip_prefix("https://github.com/")?;
        let mut parts = rest.split('/');
        let (owner, repo, kind, number) =
            (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let digits = number.split(['#', '?']).next()?;
        (kind == "pull" && !owner.is_empty() && !repo.is_empty() && digits.parse::<u64>().is_ok())
            .then(|| format!("{owner}/{repo}#{digits}"))
    })
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Step 134: see the list above. A workspace with no main session keeps none of its notes.
fn pins_become_artifacts_and_questions(c: &Connection) -> rusqlite::Result<()> {
    // The state dir is the db file's: `<state>/overlord.db`. An in-memory db has none, so no report is recognised.
    let docs_prefix = c
        .path()
        .and_then(|file| std::path::Path::new(file).parent())
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| format!("{}/docs/", dir.display()));
    let docs: Vec<(String, String, String, String, f64, f64)> = c
        .prepare(
            "SELECT workspace, title, path, links, created_ts, updated_ts FROM pins
              WHERE kind = 'doc' AND done_ts IS NULL AND path IS NOT NULL AND source IS NULL
              ORDER BY workspace, created_ts, id",
        )?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (workspace, title, path, links, created, updated) in docs {
        let taken: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM artifacts WHERE workspace = ? AND file = ? AND state = 'open')",
            [&workspace, &path],
            |r| r.get(0),
        )?;
        if taken {
            continue;
        }
        let kind = if docs_prefix
            .as_deref()
            .is_some_and(|prefix| path.starts_with(prefix))
        {
            "report"
        } else {
            "doc"
        };
        let random: Vec<u8> = c.query_row("SELECT randomblob(5)", [], |r| r.get(0))?;
        let bytes: [u8; 5] = random
            .try_into()
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        c.execute(
            "INSERT INTO artifacts (workspace, id, kind, session, slug, project, ticket_title, file, files, title,
                                    lavish_key, pr, state, created_ts, updated_ts, ended_ts)
             VALUES (?1, ?2, ?3, NULL, NULL, NULL, NULL, ?4, json_array(?4), ?5, NULL, ?6, 'open', ?7, ?8, NULL)",
            rusqlite::params![
                workspace,
                format!("art-{}", base32_id(bytes)),
                kind,
                path,
                title,
                pull_ref(&links),
                created,
                updated
            ],
        )?;
    }

    let notes: Vec<OpenNote> = c
        .prepare(
            "SELECT workspace, id, title, text, links, cmd, created_ts FROM pins
              WHERE kind = 'note' AND done_ts IS NULL AND source IS NULL
              ORDER BY workspace, created_ts, id",
        )?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (workspace, id, title, text, links, cmd, created) in notes {
        if STALE_UPGRADE_NOTES
            .iter()
            .any(|stale| title.contains(stale))
        {
            continue;
        }
        let main: Option<String> = c
            .query_row(
                "SELECT name FROM sessions WHERE workspace = ? AND main = 1 AND retired_ts IS NULL AND gone_ts IS NULL",
                [&workspace],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        let Some(main) = main else { continue };
        let question_id = format!("note-{}", id.to_lowercase());
        let lens_taken: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM lenses WHERE workspace = ? AND id = ?)",
            [&workspace, &question_id],
            |r| r.get(0),
        )?;
        if lens_taken {
            continue;
        }
        let mut context: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            // A question's context line is at most 300 characters (`lenses::questions`).
            .map(|line| line.chars().take(300).collect())
            .collect();
        let urls: Vec<String> = serde_json::from_str(&links).unwrap_or_default();
        context.extend(urls.iter().map(|url| format!("<{url}>")));
        context.truncate(6);
        // A `done` question always names the step: the note's command, else its title (a pin title is at most 80
        // characters, under a question's 120).
        let command = cmd
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| title.clone());
        let question = serde_json::json!({
            "id": question_id,
            "title": title,
            "context": context,
            "recommendation": null,
            "template": "done",
            "command": command,
        });
        let mut body = format!(
            "<section class=\"ov-section\"><h2 class=\"ov-heading\">{}</h2>",
            html_escape(&title)
        );
        if !context.is_empty() {
            body.push_str("<ul class=\"ov-list\">");
            for line in &context {
                body.push_str("<li class=\"ov-row\"><span class=\"ov-row-title ov-row-prose\">");
                body.push_str(&html_escape(line));
                body.push_str("</span></li>");
            }
            body.push_str("</ul>");
        }
        if !command.is_empty() {
            body.push_str("<pre><code>");
            body.push_str(&html_escape(&command));
            body.push_str("</code></pre>");
        }
        body.push_str("</section>");
        c.execute(
            "INSERT INTO asks (session, pid, request, html, created_ts, state, kind, slug)
             VALUES (?1, 0, ?2, ?3, ?4, 'pending', 'question', NULL)",
            rusqlite::params![main, question_id, question.to_string(), created],
        )?;
        c.execute(
            "INSERT INTO lenses (workspace, id, placement, session, title, template, body, every_s, set_by, set_ts, created_ts)
             VALUES (?1, ?2, 'chat', ?3, ?4, 'question', ?5, NULL, ?3, ?6, ?6)",
            rusqlite::params![workspace, question_id, main, title, body, created],
        )?;
    }
    c.execute_batch("DROP TABLE pins;")
}

/// Step 133's SQL: `artifacts` rebuilt with the columns an artifact of any kind needs.
const ARTIFACT_KINDS: &str = "
    CREATE TABLE new_artifacts (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        id TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('report','doc','lavish','diagram','images')),
        session TEXT,
        slug TEXT,
        project TEXT,
        ticket_title TEXT,
        file TEXT NOT NULL,
        files TEXT NOT NULL,
        title TEXT NOT NULL,
        lavish_key TEXT,
        pr TEXT,
        state TEXT NOT NULL CHECK (state IN ('open','ended','archived')),
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        ended_ts REAL,
        PRIMARY KEY (workspace, id)
    ) WITHOUT ROWID;
    INSERT INTO new_artifacts (workspace, id, kind, session, slug, project, ticket_title, file, files, title, lavish_key,
                               pr, state, created_ts, updated_ts, ended_ts)
      SELECT a.workspace, a.id, 'lavish', a.session, a.slug, s.project, s.title, a.file, json_array(a.file), a.title,
             a.lavish_key, NULL, a.state, a.created_ts, a.updated_ts, a.ended_ts
        FROM artifacts a LEFT JOIN subjects s ON s.workspace = a.workspace AND s.slug = a.slug;
    DROP TABLE artifacts;
    ALTER TABLE new_artifacts RENAME TO artifacts;
    CREATE UNIQUE INDEX artifacts_open_file ON artifacts (workspace, file) WHERE state = 'open';
    CREATE INDEX artifacts_newest ON artifacts (workspace, created_ts DESC);";

/// Step 132's SQL before the `asks.kind` check changes: each lens ask's `{id, title, actions}` as a `choice` question,
/// its answer's `action` as `choice`; the lenses those asks belong to as `question` lenses; `lenses.actions` dropped.
const LENS_ASKS_TO_QUESTIONS: &str = "
    UPDATE asks SET
      html = json_object(
        'id', json_extract(html, '$.id'),
        'title', json_extract(html, '$.title'),
        'context', json('[]'),
        'recommendation', NULL,
        'template', 'choice',
        'options', json((SELECT json_group_array(json_object('id', json_extract(a.value, '$.id'),
                                                             'label', json_extract(a.value, '$.label'),
                                                             'why', NULL))
                         FROM json_each(asks.html, '$.actions') a)),
        'recommended', (SELECT json_extract(a.value, '$.id') FROM json_each(asks.html, '$.actions') a
                        WHERE json_extract(a.value, '$.default') = 1 LIMIT 1)),
      answer = CASE WHEN answer IS NULL OR json_valid(answer) = 0 THEN answer
                    ELSE json_remove(json_set(answer, '$.choice', json_extract(answer, '$.action')), '$.action') END
    WHERE kind = 'lens' AND json_valid(html);
    UPDATE lenses SET template = 'question' WHERE actions <> '[]';
    ALTER TABLE lenses DROP COLUMN actions;";

/// Step 131's SQL: the `projects` table and the two `subjects` columns.
const PROJECTS: &str = "CREATE TABLE projects (
       workspace TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
       key TEXT NOT NULL,
       title TEXT NOT NULL,
       created_ts REAL NOT NULL,
       closed_ts REAL,
       PRIMARY KEY (workspace, key)
     ) WITHOUT ROWID;
     ALTER TABLE subjects ADD COLUMN project TEXT;
     ALTER TABLE subjects ADD COLUMN follows TEXT;
     CREATE INDEX subjects_by_project ON subjects(workspace, project) WHERE project IS NOT NULL;";

/// Step 126's tables: the custom roles, and the custom role each session runs.
const ROLES: &str = "
    CREATE TABLE roles (
      workspace   TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
      name        TEXT NOT NULL,
      description TEXT NOT NULL,
      icon        TEXT NOT NULL,
      placement   TEXT NOT NULL CHECK (placement IN ('scratch','worktree')),
      tools       TEXT NOT NULL,
      vault       INTEGER NOT NULL CHECK (vault IN (0,1)),
      model       TEXT,
      prompt      TEXT NOT NULL,
      created_by  TEXT NOT NULL,
      created_ts  REAL NOT NULL,
      updated_ts  REAL NOT NULL,
      PRIMARY KEY (workspace, name)
    ) WITHOUT ROWID;
    CREATE TABLE session_roles (
      workspace TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
      session   TEXT NOT NULL,
      role      TEXT NOT NULL,
      PRIMARY KEY (workspace, session)
    ) WITHOUT ROWID;";

/// Step 122: number every task link in the `blockers` id sequence.
fn task_dep_cards_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "ALTER TABLE task_deps ADD COLUMN card_id INTEGER;
         ALTER TABLE task_deps ADD COLUMN outcome TEXT;
         CREATE UNIQUE INDEX task_deps_card ON task_deps (card_id);",
    )?;
    let links: Vec<i64> = c
        .prepare("SELECT rowid FROM task_deps ORDER BY declared_ts, workspace, slug, on_slug")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for rowid in links {
        // AUTOINCREMENT hands `blockers` max(seq, max(id)) + 1 next, so a number taken here is never a card's.
        c.execute(
            "INSERT INTO sqlite_sequence (name, seq) SELECT 'blockers', 0
             WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'blockers')",
            [],
        )?;
        let card: i64 = c.query_row(
            "UPDATE sqlite_sequence SET seq = max(seq, (SELECT ifnull(max(id), 0) FROM blockers)) + 1
             WHERE name = 'blockers' RETURNING seq",
            [],
            |r| r.get(0),
        )?;
        c.execute(
            "UPDATE task_deps SET card_id = ?1 WHERE rowid = ?2",
            rusqlite::params![card, rowid],
        )?;
    }
    Ok(())
}

/// Step 125: one row per (workspace, session, ticket, nudge) a session was nudged on.
const NUDGES: &str = "
    CREATE TABLE nudges (
        workspace TEXT NOT NULL,
        session TEXT NOT NULL,
        slug TEXT NOT NULL,
        nudge TEXT NOT NULL,
        nudged_ts REAL NOT NULL,
        PRIMARY KEY (workspace, session, slug, nudge)
    );";

/// Step 121: `task_link_trunk_checks`.
const TRUNK_CHECKS: &str = "
    CREATE TABLE task_link_trunk_checks (
        workspace TEXT NOT NULL,
        link_id INTEGER NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('main','queue')),
        sha TEXT NOT NULL,
        name TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('pass','fail','pending')),
        url TEXT NOT NULL DEFAULT '',
        since REAL NOT NULL,
        queued INTEGER NOT NULL DEFAULT 0 CHECK (queued IN (0,1)),
        started REAL,
        finished REAL,
        PRIMARY KEY (workspace, link_id, kind, name)
    );";

/// Step 120: the status keys out of every stored watcher state and history point that holds one.
const DROP_WATCHER_STATUS: &str = "
    UPDATE watchers SET state = json_remove(state, '$.current_status', '$.previous_status', '$.waiting_on')
     WHERE json_valid(state) AND json_type(state) = 'object'
       AND (json_type(state, '$.current_status') IS NOT NULL OR json_type(state, '$.previous_status') IS NOT NULL
            OR json_type(state, '$.waiting_on') IS NOT NULL);
    UPDATE watcher_history SET state = json_remove(state, '$.current_status', '$.previous_status', '$.waiting_on')
     WHERE json_valid(state) AND json_type(state) = 'object'
       AND (json_type(state, '$.current_status') IS NOT NULL OR json_type(state, '$.previous_status') IS NOT NULL
            OR json_type(state, '$.waiting_on') IS NOT NULL);";

/// Step 129's rows, columns and tables. The self-review of a head is a row of `merge_self_reviews`: the holder's own
/// `omp-review` or `ocr` run, the findings it left open and what it found and fixed.
const REVIEWER_POOL_GONE: &str = "
    CREATE TABLE merge_self_reviews (
      id INTEGER PRIMARY KEY,
      workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
      repo TEXT NOT NULL, pr INTEGER NOT NULL, sha TEXT NOT NULL,
      tool TEXT NOT NULL CHECK (tool IN ('omp-review','ocr')),
      findings INTEGER NOT NULL CHECK (findings >= 0),
      summary TEXT NOT NULL,
      session TEXT NOT NULL,
      ts REAL NOT NULL
    );
    CREATE INDEX merge_self_reviews_head ON merge_self_reviews (workspace, repo, pr, sha, ts);
    DROP TABLE merge_reviews;
    DROP TABLE review_requests;
    ALTER TABLE merge_slot DROP COLUMN reviewer;
    ALTER TABLE merge_slot DROP COLUMN async_review;
    ALTER TABLE merge_slot DROP COLUMN async_settled_ts;
    ALTER TABLE merge_head_facts DROP COLUMN clean_rebase_of;
    UPDATE subjects SET session = NULL WHERE EXISTS (SELECT 1 FROM sessions s
      WHERE s.workspace = subjects.workspace AND s.name = subjects.session AND s.profile = 'reviewer');
    DELETE FROM sessions WHERE profile = 'reviewer';
    ALTER TABLE probes ADD COLUMN asked_ts REAL;
    DROP INDEX sessions_instance;
    DROP INDEX sessions_live_instance;
    ALTER TABLE sessions DROP COLUMN instance;
    CREATE UNIQUE INDEX sessions_standing ON sessions (workspace, profile)
      WHERE retired_ts IS NULL AND profile IN ('orchestrator','sweeper');
    CREATE INDEX sessions_live_standing ON sessions (workspace, profile) WHERE retired_ts IS NULL;
    ALTER TABLE blockers DROP COLUMN nudges;
    UPDATE OR IGNORE settings SET id = 'orchestrator.spawn-backoff-seconds'
     WHERE id = 'reviewers.spawn-backoff-seconds';
    DELETE FROM blockers WHERE name IN ('agent-review-done', 'pool-review-done');
    DELETE FROM settings
     WHERE id LIKE 'reviewers.%'
        OR id LIKE 'merge.async_review.%'
        OR id LIKE 'idleness.review-%'
        OR id IN ('sessions.mcp.reviewer', 'sessions.skills.reviewer', 'sessions.browser.reviewer');
    DELETE FROM skill_entry_drops WHERE setting = 'sessions.skills.reviewer';
    DELETE FROM role_models WHERE role = 'reviewer';
    DELETE FROM role_stacks WHERE role = 'reviewer';
    DELETE FROM role_stack_revisions WHERE role = 'reviewer';
    DELETE FROM part_blocks WHERE EXISTS (SELECT 1 FROM parts p WHERE p.workspace = part_blocks.workspace
                                            AND p.id = part_blocks.part AND p.role = 'reviewer') OR part = 'reviewer';
    DELETE FROM part_rules WHERE EXISTS (SELECT 1 FROM parts p WHERE p.workspace = part_rules.workspace
                                           AND p.id = part_rules.part AND p.role = 'reviewer') OR part = 'reviewer';
    DELETE FROM part_revisions WHERE EXISTS (SELECT 1 FROM parts p WHERE p.workspace = part_revisions.workspace
                                               AND p.id = part_revisions.part AND p.role = 'reviewer') OR part = 'reviewer';
    DELETE FROM parts WHERE role = 'reviewer' OR id = 'reviewer';
    DELETE FROM prompt_overrides WHERE id = 'reviewer';";

/// Step 118's table.
const GUARD_RULE_GRANT: &str = "
    CREATE TABLE guard_rule_grant (
      id         INTEGER PRIMARY KEY,
      workspace  TEXT NOT NULL,
      session    TEXT NOT NULL,
      rule       TEXT NOT NULL,
      scope      TEXT NOT NULL CHECK (scope IN ('once','minutes','session')),
      call       TEXT,
      granted_by TEXT NOT NULL,
      granted_ts REAL NOT NULL,
      expires_ts REAL,
      ended_ts   REAL,
      ended_how  TEXT,
      CHECK ((scope = 'once') = (call IS NOT NULL)),
      CHECK ((scope = 'minutes') = (expires_ts IS NOT NULL))
    );
    CREATE INDEX guard_rule_grant_open ON guard_rule_grant (workspace, session) WHERE ended_ts IS NULL;";

/// Step 123's table and column.
const LENSES: &str = "
    ALTER TABLE probes ADD COLUMN purpose TEXT NOT NULL DEFAULT 'condition'
      CHECK (purpose IN ('condition','lens'));
    CREATE TABLE lenses (
      workspace  TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
      id         TEXT NOT NULL,
      placement  TEXT NOT NULL CHECK (placement IN ('dashboard','chat')),
      session    TEXT,
      title      TEXT NOT NULL,
      template   TEXT,
      body       TEXT,
      every_s    INTEGER,
      shown      TEXT,
      shown_ts   REAL,
      error      TEXT,
      run_ts     REAL,
      set_by     TEXT NOT NULL,
      set_ts     REAL NOT NULL,
      created_ts REAL NOT NULL,
      PRIMARY KEY (workspace, id),
      CHECK ((placement = 'chat') = (session IS NOT NULL))
    ) WITHOUT ROWID;";

/// Step 130's tables and column.
const EGRESS: &str = "
    ALTER TABLE client_tokens ADD COLUMN lens TEXT;
    CREATE TABLE egress_hosts (
      workspace   TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
      owner       TEXT NOT NULL,
      host        TEXT NOT NULL,
      calls       INTEGER NOT NULL DEFAULT 0,
      bytes       INTEGER NOT NULL DEFAULT 0,
      last_status INTEGER,
      last_ts     REAL NOT NULL,
      revoked     INTEGER NOT NULL DEFAULT 0 CHECK (revoked IN (0,1)),
      PRIMARY KEY (workspace, owner, host)
    ) WITHOUT ROWID;
    CREATE TABLE egress_secrets (
      workspace    TEXT NOT NULL REFERENCES workspaces(key) ON DELETE CASCADE,
      owner        TEXT NOT NULL,
      ref          TEXT NOT NULL,
      host         TEXT NOT NULL,
      placement    TEXT NOT NULL,
      state        TEXT NOT NULL CHECK (state IN ('pending','granted','denied')),
      approval     INTEGER,
      requested_ts REAL NOT NULL,
      decided_ts   REAL,
      PRIMARY KEY (workspace, owner, ref, host)
    ) WITHOUT ROWID;";

/// Step 119: condition tokens, reviewed custom conditions and condition review requests.
fn conditions_step(c: &Connection) -> rusqlite::Result<()> {
    edit_table_sql(
        c,
        "client_tokens",
        "kind IN ('session','user','loup'))",
        "kind IN ('session','user','loup','condition'))",
        119,
    )?;
    edit_table_sql(
        c,
        "review_requests",
        "kind IN ('merge'))",
        "kind IN ('merge','condition'))",
        119,
    )?;
    c.execute_batch(
        "ALTER TABLE review_requests ADD COLUMN probe TEXT;
         ALTER TABLE probes ADD COLUMN title TEXT NOT NULL DEFAULT '';
         ALTER TABLE probes ADD COLUMN params TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE probes ADD COLUMN state TEXT NOT NULL DEFAULT 'pending'
           CHECK (state IN ('pending','accepted','rejected'));
         ALTER TABLE probes ADD COLUMN reasons TEXT;
         ALTER TABLE probes ADD COLUMN reviewed_by TEXT;
         ALTER TABLE probes ADD COLUMN reviewed_ts REAL;
         UPDATE probes SET title = name;",
    )
}

/// Step 116: a wait of an open ticket that was not released becomes a card (`merged` and a `live` pull request:
/// `outside-pr-merged`; `node`: `node-online`; `live` sha: `overlord-live`; `main`: a `parked` card the workspace's main
/// session owns). A `live` pull request URL loses its "and live" half: no case reads it. Then `waits` is dropped.
const RETIRE_WAITS: &str = "
    INSERT INTO blockers (workspace, slug, kind, name, target, prose, owner, raised_by, raised_ts)
    SELECT w.workspace, w.slug,
           CASE WHEN w.kind = 'main' THEN 'parked' ELSE 'wait' END,
           CASE WHEN w.kind = 'main' THEN 'parked'
                WHEN w.kind = 'node' THEN 'node-online'
                WHEN w.kind = 'live' AND w.target NOT LIKE 'https://%' THEN 'overlord-live'
                ELSE 'outside-pr-merged' END,
           CASE WHEN w.kind = 'main' THEN NULL ELSE w.target END,
           CASE WHEN w.kind = 'main' THEN 'waited on the main session (migrated)'
                WHEN w.kind = 'node' THEN 'Waits for node ' || w.target || ' to come back online (migrated)'
                WHEN w.kind = 'live' AND w.target NOT LIKE 'https://%'
                     THEN 'Waits for Overlord commit ' || w.target || ' to be live (migrated)'
                ELSE 'Waits for ' || w.target || ' to merge (migrated)' END,
           CASE WHEN w.kind = 'main'
                THEN coalesce((SELECT name FROM sessions m WHERE m.workspace = w.workspace AND m.main = 1), 'main')
                END,
           min(w.session), min(w.declared_ts)
      FROM waits w
      JOIN subjects s ON s.workspace = w.workspace AND s.slug = w.slug
     WHERE w.released_ts IS NULL AND w.held_ts IS NULL AND s.closed_ts IS NULL AND s.session = w.session
     GROUP BY w.workspace, w.slug, 3, 4, 5;
    DELETE FROM settings WHERE id IN ('supervisor.wait-stall-seconds', 'supervisor.stall.held-ticket-seconds',
  'supervisor.ticket-nudge-seconds', 'supervisor.idle-nudge-minutes', 'supervisor.nudge-window-minutes',
  'supervisor.main-wait-remind-minutes', 'reviewers.idle-held-minutes', 'reviewers.working-held-minutes');
DROP TABLE waits;";

/// Step 113's table.
const TASK_DEPS: &str = "
    CREATE TABLE task_deps (
      workspace   TEXT NOT NULL,
      slug        TEXT NOT NULL,
      on_slug     TEXT NOT NULL,
      reason      TEXT NOT NULL,
      declared_by TEXT NOT NULL,
      declared_ts REAL NOT NULL,
      resolved_ts REAL,
      resolved_by TEXT,
      woken_ts    REAL,
      PRIMARY KEY (workspace, slug, on_slug),
      FOREIGN KEY (workspace, slug)    REFERENCES subjects(workspace, slug) ON DELETE CASCADE,
      FOREIGN KEY (workspace, on_slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE,
      CHECK (slug <> on_slug)
    );
    CREATE INDEX task_deps_on ON task_deps (workspace, on_slug) WHERE resolved_ts IS NULL;";

/// Step 114's tables.
const BLOCKERS: &str = "
    CREATE TABLE blockers (
      id          INTEGER PRIMARY KEY AUTOINCREMENT,
      workspace   TEXT NOT NULL,
      slug        TEXT NOT NULL,
      kind        TEXT NOT NULL CHECK (kind IN ('wait','parked','rule','broken-infra','broken-agent')),
      name        TEXT NOT NULL,
      target      TEXT,
      prose       TEXT NOT NULL,
      detail      TEXT,
      owner       TEXT,
      raised_by   TEXT NOT NULL,
      raised_ts   REAL NOT NULL,
      next_ts     REAL,
      every_s     REAL,
      checks      INTEGER NOT NULL DEFAULT 0,
      broken_runs INTEGER NOT NULL DEFAULT 0,
      last_ts     REAL,
      rung        INTEGER NOT NULL DEFAULT 0,
      nudges      INTEGER NOT NULL DEFAULT 0,
      cleared_ts  REAL,
      cleared_by  TEXT,
      outcome     TEXT,
      woken_ts    REAL,
      FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    );
    CREATE INDEX blockers_open ON blockers (workspace, slug) WHERE cleared_ts IS NULL;
    CREATE TABLE probes (
      workspace   TEXT NOT NULL,
      name        TEXT NOT NULL,
      description TEXT NOT NULL,
      script      TEXT NOT NULL,
      created_by  TEXT NOT NULL,
      created_ts  REAL NOT NULL,
      PRIMARY KEY (workspace, name)
    );";

/// Step 112's column and table.
const USER_SCHEDULES: &str = "
    ALTER TABLE crons ADD COLUMN proposed_by TEXT;
    CREATE TABLE schedule_runs (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      workspace TEXT NOT NULL,
      name TEXT NOT NULL,
      ts REAL NOT NULL,
      status TEXT NOT NULL CHECK (status IN ('dispatched','failed')),
      ticket TEXT,
      session TEXT,
      error TEXT,
      FOREIGN KEY (workspace, name) REFERENCES crons(workspace, name) ON DELETE CASCADE
    );
    CREATE INDEX schedule_runs_by_cron ON schedule_runs(workspace, name, ts);";

/// Step 110's rows and columns.
const SWEEPER_GONE: &str = "
    DELETE FROM sessions WHERE profile = 'sweeper';
    DELETE FROM cron_schedule WHERE name = 'sweeper-pass';
    DELETE FROM crons WHERE name = 'sweeper-pass';
    DELETE FROM jobs WHERE type = 'sweeper.pass';
    DELETE FROM job_state WHERE job = 'sweeper';
    DROP TABLE sweeper_checks;
    DROP TABLE sweeper_runs;
    DELETE FROM settings
     WHERE id LIKE 'sweeper.%'
        OR id IN ('sessions.mcp.sweeper', 'sessions.skills.sweeper', 'sessions.browser.sweeper', 'vocab.sweeper');
    DELETE FROM skill_entry_drops WHERE setting = 'sessions.skills.sweeper';
    DELETE FROM role_models WHERE role = 'sweeper';
    DELETE FROM role_stacks WHERE role = 'sweeper';
    DELETE FROM role_stack_revisions WHERE role = 'sweeper';
    DELETE FROM part_blocks WHERE EXISTS (SELECT 1 FROM parts p WHERE p.workspace = part_blocks.workspace
                                            AND p.id = part_blocks.part AND p.role = 'sweeper') OR part = 'sweeper';
    DELETE FROM part_rules WHERE EXISTS (SELECT 1 FROM parts p WHERE p.workspace = part_rules.workspace
                                           AND p.id = part_rules.part AND p.role = 'sweeper') OR part = 'sweeper';
    DELETE FROM part_revisions WHERE EXISTS (SELECT 1 FROM parts p WHERE p.workspace = part_revisions.workspace
                                               AND p.id = part_revisions.part AND p.role = 'sweeper') OR part = 'sweeper';
    DELETE FROM parts WHERE role = 'sweeper' OR id = 'sweeper';
    DELETE FROM prompt_overrides WHERE id = 'sweeper';
    UPDATE pins SET end_reason = 'done' WHERE end_reason = 'swept';
    UPDATE pins SET end_reason = 'done' WHERE end_reason IS NULL AND resolved_by IS NOT NULL;
    UPDATE pins SET done_ts = (julianday('now') - 2440587.5) * 86400.0, updated_ts = (julianday('now') - 2440587.5) * 86400.0,
                    end_reason = 'done'
     WHERE source = 'sweeper' AND done_ts IS NULL;
    ALTER TABLE pins DROP COLUMN keep_kind;
    ALTER TABLE pins DROP COLUMN resolved_by;
    ALTER TABLE pins DROP COLUMN evidence;
    ALTER TABLE pins DROP COLUMN told_ts;";

/// Step 107's deletion and table.
const MCP_DEFAULTS_AND_USER_APPROVALS: &str = "
    DELETE FROM settings
     WHERE value = ''
       AND id IN ('sessions.mcp.worker', 'sessions.mcp.documentalist', 'sessions.mcp.reviewer',
                  'sessions.mcp.orchestrator', 'sessions.mcp.sweeper');
    CREATE TABLE user_approvals (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL,
        requester_kind TEXT NOT NULL CHECK (requester_kind IN ('session','user','overlordd')),
        requester TEXT NOT NULL,
        verb TEXT NOT NULL,
        argv TEXT NOT NULL CHECK (json_valid(argv)),
        digest TEXT NOT NULL,
        why TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('pending','approved','denied','used','expired')),
        requested_ts REAL NOT NULL,
        decided_ts REAL,
        used_ts REAL
    );
    CREATE INDEX user_approvals_by_call ON user_approvals (requester_kind, requester, digest, state);";

/// Step 106's columns and table.
const CI_PROGRESS: &str = "
    ALTER TABLE task_link_checks ADD COLUMN queued INTEGER NOT NULL DEFAULT 0 CHECK (queued IN (0,1));
    ALTER TABLE task_link_checks ADD COLUMN started REAL;
    ALTER TABLE task_link_checks ADD COLUMN finished REAL;
    CREATE TABLE check_durations (
        workspace TEXT NOT NULL,
        repo TEXT NOT NULL,
        name TEXT NOT NULL,
        head TEXT NOT NULL,
        seconds REAL NOT NULL CHECK (seconds >= 0),
        finished REAL NOT NULL,
        PRIMARY KEY (workspace, repo, name, head)
    );
    CREATE INDEX check_durations_recent ON check_durations (workspace, repo, name, finished);";

/// Step 103's column.
const HEAD_FACTS_CLEAN_REBASE: &str =
    "ALTER TABLE merge_head_facts ADD COLUMN clean_rebase_of TEXT NOT NULL DEFAULT '[]';";

/// Step 104's columns.
const DELTA_REVIEW_AND_GREEN_GATE: &str = "
    ALTER TABLE review_requests ADD COLUMN delta_from TEXT;
    ALTER TABLE review_requests ADD COLUMN fell_back TEXT;
    ALTER TABLE review_requests ADD COLUMN drop_due INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE merge_reviews ADD COLUMN kind TEXT NOT NULL DEFAULT 'full' CHECK (kind IN ('full','delta','fallback'));
    ALTER TABLE merge_reviews ADD COLUMN delta_from TEXT;
    ALTER TABLE task_links ADD COLUMN checks_head TEXT;
    ALTER TABLE task_links ADD COLUMN checks_head_ts REAL;";

/// Step 96's index: a session's tokens by the workspace and the name it was minted under.
const CLIENT_TOKENS_BY_SESSION: &str =
    "CREATE INDEX client_tokens_by_session ON client_tokens (workspace, session);";

/// Step 99's table: the daemon's cross-process event channel (see that step). `event` is a
/// `overlord::daemon::events::DaemonEvent` variant name, checked by the reader rather than by a CHECK constraint: the
/// set of events is code's, and a db constraint on it would refuse a release that adds one.
const DAEMON_EVENTS: &str = "
    CREATE TABLE daemon_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        event TEXT NOT NULL,
        published_ts REAL NOT NULL
    );";
/// The tables whose `repo` names a GitHub repository (`owner/name`), the value every read compares case-insensitively
/// and every index on the column keys. `subjects.repo` and `footprint_*.repo` are **not** here: they hold directories
/// on disk (`/var/lib/overlord/perso/overlord`), whose case is the filesystem's.
const REPO_SLUGS: &str = "
    UPDATE merge_slot SET repo = lower(repo);
    UPDATE merge_reviews SET repo = lower(repo);
    UPDATE review_requests SET repo = lower(repo);
    UPDATE merge_head_facts SET repo = lower(repo);
    UPDATE merge_train SET repo = lower(repo);
    UPDATE merge_train_member SET repo = lower(repo);
    UPDATE task_links SET repo = lower(repo);
    UPDATE admin_merge_grant SET repo = lower(repo);
    UPDATE admin_merge_event SET repo = lower(repo);
    UPDATE protected_push_grant SET repo = lower(repo);
    UPDATE protected_push_event SET repo = lower(repo);";

/// One row per `(workspace, repo, pr, sha)`, the newest kept: the 5 pairs two spellings of one repository left behind
/// are otherwise refused by `merge_head_facts`' primary key once its `repo` is lowercased. Ties break on `rowid`, so
/// the step is deterministic whatever the timestamps are.
const REPO_HEAD_FACTS_DEDUP: &str = "
    DELETE FROM merge_head_facts
     WHERE EXISTS (SELECT 1 FROM merge_head_facts g
                    WHERE g.workspace = merge_head_facts.workspace
                      AND lower(g.repo) = lower(merge_head_facts.repo)
                      AND g.pr = merge_head_facts.pr AND g.sha = merge_head_facts.sha
                      AND (g.ts > merge_head_facts.ts
                           OR (g.ts = merge_head_facts.ts AND g.rowid > merge_head_facts.rowid)));";

/// One `DELETE` per UNIQUE or PRIMARY KEY that names `repo`, beside [`REPO_HEAD_FACTS_DEDUP`]: two spellings of one
/// repository are two rows no key forbids until both are lowercased, so each table keeps one row per key first. Every
/// statement mirrors one constraint — the same columns, the same partial predicate — and keeps the greatest `rowid`;
/// the two `WITHOUT ROWID` grant tables, which have none, keep the greatest `(granted_ts, repo)` instead. The
/// predicate is repeated on the row `g` too: a row the constraint does not cover (`merge_slot`'s `merged`, say) shares
/// no key with the kept one, so it is never dropped. Deterministic whatever the insertion order, and it can only ever
/// drop the row the constraint itself would have refused.
const REPO_KEY_DEDUP: &str = "
    DELETE FROM merge_slot
     WHERE (pr IS NOT NULL AND state IN ('preparing','ready','called','expired'))
       AND EXISTS (SELECT 1 FROM merge_slot g
                    WHERE g.workspace = merge_slot.workspace AND lower(g.repo) = lower(merge_slot.repo)
                      AND g.pr = merge_slot.pr
                      AND (g.pr IS NOT NULL AND g.state IN ('preparing','ready','called','expired'))
                      AND g.rowid > merge_slot.rowid);
    DELETE FROM merge_train
     WHERE train_pr IS NOT NULL
       AND EXISTS (SELECT 1 FROM merge_train g
                    WHERE g.workspace = merge_train.workspace AND lower(g.repo) = lower(merge_train.repo)
                      AND g.train_pr = merge_train.train_pr
                      AND g.train_pr IS NOT NULL
                      AND g.rowid > merge_train.rowid);
    DELETE FROM merge_train
     WHERE state = 'assembling'
       AND EXISTS (SELECT 1 FROM merge_train g
                    WHERE g.workspace = merge_train.workspace AND lower(g.repo) = lower(merge_train.repo)
                      AND g.base = merge_train.base AND g.driver = merge_train.driver
                      AND g.state = 'assembling'
                      AND g.rowid > merge_train.rowid);
    DELETE FROM task_links
     WHERE pr IS NOT NULL
       AND EXISTS (SELECT 1 FROM task_links g
                    WHERE g.workspace = task_links.workspace AND lower(g.repo) = lower(task_links.repo)
                      AND g.pr = task_links.pr
                      AND g.pr IS NOT NULL
                      AND g.rowid > task_links.rowid);
    DELETE FROM admin_merge_grant
     WHERE EXISTS (SELECT 1 FROM admin_merge_grant g
                    WHERE g.workspace = admin_merge_grant.workspace AND lower(g.repo) = lower(admin_merge_grant.repo)
                      AND g.pr = admin_merge_grant.pr AND g.session = admin_merge_grant.session
                      AND (g.granted_ts > admin_merge_grant.granted_ts
                           OR (g.granted_ts = admin_merge_grant.granted_ts
                               AND g.repo COLLATE BINARY > admin_merge_grant.repo COLLATE BINARY)));
    DELETE FROM protected_push_grant
     WHERE EXISTS (SELECT 1 FROM protected_push_grant g
                    WHERE g.workspace = protected_push_grant.workspace
                      AND lower(g.repo) = lower(protected_push_grant.repo)
                      AND g.branch = protected_push_grant.branch AND g.session = protected_push_grant.session
                      AND (g.granted_ts > protected_push_grant.granted_ts
                           OR (g.granted_ts = protected_push_grant.granted_ts
                               AND g.repo COLLATE BINARY > protected_push_grant.repo COLLATE BINARY)));";

/// `merge_event` by its slot: all 17 readers lead with `(workspace, slot_no)` and most add `kind`. The slot alone is
/// the index's last column, so the id-range folds (`telemetry::pass`) keep rowid order and need no sort.
const MERGE_EVENT_SLOT: &str = "CREATE INDEX merge_event_slot ON merge_event (workspace, slot_no);";

/// The live session of a `(workspace, profile, instance)`: what `store::sessions`' `standing_sessions`, `by_instance`
/// and `record_standing` look up. `sessions_instance` cannot serve them — step 97 widened its predicate to every
/// singleton profile ([`SINGLETON_PROFILES`]), but it stays a literal `profile IN (…)` list the planner cannot prove a
/// bound `profile=?` belongs to (`INDEXED BY sessions_instance` on such a read is `no query solution`), so it keeps its
/// uniqueness role alone and this index its lookup one.
const SESSIONS_LIVE_INSTANCE: &str = "CREATE INDEX sessions_live_instance ON sessions (workspace, profile, instance) WHERE retired_ts IS NULL;";

/// Step 100's changes, in the order they must run: the duplicate rows every repo-keyed table holds go before the
/// lowercasing that would collide them, the rest is independent.
fn repo_case_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(REPO_HEAD_FACTS_DEDUP)?;
    c.execute_batch(REPO_KEY_DEDUP)?;
    c.execute_batch(REPO_SLUGS)?;
    c.execute_batch(MERGE_EVENT_SLOT)?;
    c.execute_batch(SESSIONS_LIVE_INSTANCE)?;
    Ok(())
}

/// Step 101's indexes: one per table the daily retention pass bounds. Nothing else changes.
const RETENTION_INDEXES: &str = "
    CREATE INDEX watcher_history_ts ON watcher_history (ts);
    CREATE INDEX web_audit_ts ON web_audit (ts);
    CREATE INDEX memory_docs_by_source_ts ON memory_docs (workspace, source, ts);
";

/// Step 94's tables. A park is all four `parked_*` columns or none.
const NODE_PLACEMENTS: &str = "
    CREATE TABLE node_placements (
        session TEXT NOT NULL PRIMARY KEY,
        node TEXT NOT NULL,
        node_name TEXT NOT NULL,
        replica TEXT NOT NULL,
        cwd TEXT,
        label TEXT NOT NULL,
        status TEXT,
        stopping TEXT CHECK (stopping IN ('forget', 'keep')),
        events_through INTEGER NOT NULL CHECK (events_through >= 0),
        parked_since REAL,
        parked_reason TEXT CHECK (parked_reason IN ('silent', 'revoked')),
        parked_choice TEXT CHECK (parked_choice IN ('wait', 'move', 'fail')),
        parked_events_through INTEGER,
        CHECK ((parked_reason IS NULL) = (parked_since IS NULL)
               AND (parked_reason IS NULL) = (parked_choice IS NULL)
               AND (parked_reason IS NULL) = (parked_events_through IS NULL))
    ) WITHOUT ROWID;
    CREATE TABLE node_abandoned (
        session TEXT NOT NULL,
        node TEXT NOT NULL,
        PRIMARY KEY (session, node)
    ) WITHOUT ROWID;
    CREATE TABLE node_frames (
        node TEXT NOT NULL PRIMARY KEY,
        taken_through INTEGER NOT NULL CHECK (taken_through >= 0)
    ) WITHOUT ROWID;";

/// Step 102's `sessions`: `CHECK (main = 0 OR profile = 'lead')` cannot refuse `main = 1, profile IS NULL`, since a
/// CHECK that evaluates to NULL passes; `IS` is null-safe, so a main session with no profile is refused.
const SESSIONS_NULL_SAFE_MAIN: &str = "(
    workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
    name TEXT NOT NULL,
    profile TEXT CHECK (profile IS NULL OR profile IN ('lead','worker','scout','triager','reviewer','orchestrator','sweeper','documentalist')),
    main INTEGER NOT NULL DEFAULT 0 CHECK (main IN (0,1)),
    instance TEXT,            -- the scout's source, the reviewer's slot; NULL otherwise
    pane TEXT,                -- the home (the session host's label/home id)
    home TEXT,                -- the directory it runs in
    brief TEXT,               -- the filled profile prompt file
    model TEXT,
    session_file TEXT,         -- the session file
    created_ts REAL NOT NULL,
    joined_ts REAL,
    last_activity_ts REAL,
    retired_ts REAL,
    gone_ts REAL,
    idle_ts REAL NOT NULL DEFAULT 0,   -- reviewers' last idle
    scan_start_ts REAL,                -- scouts
    scan_end_ts REAL,                  -- scouts
    node TEXT,
    PRIMARY KEY (workspace, name),
    CHECK (main = 0 OR profile IS 'lead')
)";

/// Step 102's `subject_notes` and `subject_alerts`: `(workspace, slug)` is a ticket's, so a note or an alert cannot
/// outlive the ticket it is on.
const SUBJECT_NOTES_SUBJECT: &str = "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        text TEXT NOT NULL,
        ts REAL NOT NULL,
        FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    )";

const SUBJECT_ALERTS_SUBJECT: &str = "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slug TEXT NOT NULL,
        kind TEXT NOT NULL,
        since_ts REAL NOT NULL,
        detail TEXT NOT NULL,
        opened_ts REAL NOT NULL,
        cleared_ts REAL,
        cleared_by TEXT,
        FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    )";

/// Step 102's `idle_watches` and `waits`: the ticket a nudge or a wait names, and the row it belongs to.
const IDLE_WATCHES_SUBJECT: &str = "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        session TEXT NOT NULL,
        slug TEXT NOT NULL,
        nudged_ts REAL,
        PRIMARY KEY (workspace, session, slug),
        FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    )";

const WAITS_SUBJECT: &str = "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('merged','live','main','node')),
        target TEXT NOT NULL DEFAULT '',
        declared_ts REAL NOT NULL,
        checked_ts REAL,
        held_ts REAL,
        evidence TEXT,
        released_ts REAL,
        woken_ts REAL,
        PRIMARY KEY (workspace, slug, kind, target),
        FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    )";

/// Step 102's `task_links` and `merge_slot`: a pull request, a slot, is a ticket's work, so neither outlives it.
const TASK_LINKS_SUBJECT: &str = "(
                link_id INTEGER PRIMARY KEY,
                workspace TEXT NOT NULL,
                slug TEXT NOT NULL,
                repo TEXT NOT NULL,
                base TEXT NOT NULL DEFAULT '',
                branch TEXT NOT NULL DEFAULT '',
                pr INTEGER,
                state TEXT NOT NULL CHECK (state IN ('pending','open','merged','closed','refused')),
                head TEXT NOT NULL DEFAULT '',
                how TEXT NOT NULL,
                slot_no INTEGER,
                seen_ts REAL NOT NULL, merge_sha TEXT, repo_id INTEGER,
                CHECK ((pr IS NULL) = (state = 'pending')),
                FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
            )";

const MERGE_SLOT_SUBJECT: &str = "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slot_no INTEGER NOT NULL,
        repo TEXT NOT NULL,
        base TEXT NOT NULL,
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        pr INTEGER,
        head_sha TEXT NOT NULL DEFAULT '',
        state TEXT NOT NULL CHECK (state IN
            ('ordered','preparing','ready','called','merged','expired','cancelled')),
        areas TEXT NOT NULL DEFAULT '[]',
        size TEXT NOT NULL DEFAULT 'medium' CHECK (size IN ('small','medium','large')),
        eta_minutes INTEGER,
        depends TEXT NOT NULL DEFAULT '[]',
        note TEXT,
        reviewer TEXT,
        called_ts REAL,
        expires_ts REAL,
        phase_ts REAL,
        ordered_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        async_review INTEGER NOT NULL DEFAULT 0,
        async_settled_ts REAL, ci_override_head TEXT, ci_override_checks TEXT, default_base TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (workspace, slot_no),
        FOREIGN KEY (workspace, slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    )";

/// Step 102's `jobs_dead`: its `job_id` is the integer id its job had, never the text of one (`jobs.id` is an
/// `INTEGER`, and a `TEXT` id never equals it, so nothing could join the two). A value that is not an integer is no
/// id: a dead letter outlives the job it names by design (`bury` deletes the job in the same transaction), so it
/// references no row and carries no foreign key.
const JOBS_DEAD_JOB_ID: &str = "(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        job_id INTEGER CHECK (job_id IS NULL OR typeof(job_id) = 'integer'),
        type TEXT NOT NULL,
        payload TEXT NOT NULL,
        enqueued REAL NOT NULL,
        dead REAL NOT NULL,
        error TEXT NOT NULL
    )";

/// Step 102's `session_names`: a reserved name is the name as it is written (`sessions.name` is BINARY), so one name
/// is one row. Case-blindness lives in the code (`swarm::names::used_names` lowercases both sides,
/// `store::sessions::name_held_elsewhere` compares `COLLATE NOCASE`), where it covers the sessions table too.
const SESSION_NAMES_BINARY: &str = "(name TEXT PRIMARY KEY) WITHOUT ROWID";

/// The `cron_schedule` step 102 builds in place of the old one: the cron a fire time belongs to is its workspace and
/// its name, not the `format!("{key}#{name}")` a verb concatenated, and a removed cron has no fire time.
const CRON_SCHEDULE_PARTS: &str = "
    CREATE TABLE cron_schedule_new (
        workspace TEXT NOT NULL,
        name TEXT NOT NULL,
        schedule TEXT NOT NULL,
        next_run REAL,
        PRIMARY KEY (workspace, name),
        FOREIGN KEY (workspace, name) REFERENCES crons(workspace, name) ON DELETE CASCADE
    );";

/// The `cron_changes` step 102 builds: a change names its cron by its parts. No foreign key: `cron rm` deletes the row
/// and publishes the change after it, so a change naming a cron that is gone is the normal case, and the applier
/// drops the job that change names.
const CRON_CHANGES_PARTS: &str = "
    CREATE TABLE cron_changes_new (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL,
        name TEXT NOT NULL
    );";

/// Step 102's repairs, before the constraints they make room for: a row that violates one is repaired, never deleted,
/// and the runner refuses a step that leaves a dangling reference.
const CONSTRAINT_GAP_REPAIRS: &str = "
    -- F23: a main session is a lead one; the row the old CHECK let through is given the profile it was missing.
    UPDATE sessions SET profile = 'lead' WHERE main = 1 AND profile IS NULL;
    -- F24: a row of a slug no ticket holds. The ticket is gone, so the rows that named it go.
    DELETE FROM subject_notes WHERE NOT EXISTS (SELECT 1 FROM subjects s WHERE s.workspace = subject_notes.workspace AND s.slug = subject_notes.slug);
    DELETE FROM subject_alerts WHERE NOT EXISTS (SELECT 1 FROM subjects s WHERE s.workspace = subject_alerts.workspace AND s.slug = subject_alerts.slug);
    DELETE FROM idle_watches WHERE NOT EXISTS (SELECT 1 FROM subjects s WHERE s.workspace = idle_watches.workspace AND s.slug = idle_watches.slug);
    DELETE FROM waits WHERE NOT EXISTS (SELECT 1 FROM subjects s WHERE s.workspace = waits.workspace AND s.slug = waits.slug);
    DELETE FROM task_links WHERE NOT EXISTS (SELECT 1 FROM subjects s WHERE s.workspace = task_links.workspace AND s.slug = task_links.slug);
    DELETE FROM merge_slot WHERE NOT EXISTS (SELECT 1 FROM subjects s WHERE s.workspace = merge_slot.workspace AND s.slug = merge_slot.slug);
    -- F25: a fact's body is JSON. One that is not reads as no body at all: its kind, key and times are the fact.
    UPDATE facts SET body = '{}' WHERE NOT json_valid(body);
    -- F28: the fire time of a cron that is gone (`cron rm` left it, or a step dropped the row).
    DELETE FROM cron_schedule WHERE NOT EXISTS (SELECT 1 FROM crons r WHERE r.workspace || '#' || r.name = cron_schedule.job_id);
";

/// Step 102's rebuilds: the table, its columns with the constraint it gains, and the projection of its old columns.
const CONSTRAINT_GAP_REBUILDS: &[(&str, &str, &str)] = &[
    (
        "sessions",
        SESSIONS_NULL_SAFE_MAIN,
        "workspace, name, profile, main, instance, pane, home, brief, model, session_file, created_ts, joined_ts, \
         last_activity_ts, retired_ts, gone_ts, idle_ts, scan_start_ts, scan_end_ts, node",
    ),
    (
        "subject_notes",
        SUBJECT_NOTES_SUBJECT,
        "id, workspace, slug, session, text, ts",
    ),
    (
        "subject_alerts",
        SUBJECT_ALERTS_SUBJECT,
        "id, workspace, slug, kind, since_ts, detail, opened_ts, cleared_ts, cleared_by",
    ),
    (
        "idle_watches",
        IDLE_WATCHES_SUBJECT,
        "workspace, session, slug, nudged_ts",
    ),
    (
        "waits",
        WAITS_SUBJECT,
        "workspace, slug, session, kind, target, declared_ts, checked_ts, held_ts, evidence, released_ts, woken_ts",
    ),
    (
        "task_links",
        TASK_LINKS_SUBJECT,
        "link_id, workspace, slug, repo, base, branch, pr, state, head, how, slot_no, seen_ts, merge_sha, repo_id",
    ),
    (
        "merge_slot",
        MERGE_SLOT_SUBJECT,
        "workspace, slot_no, repo, base, slug, session, pr, head_sha, state, areas, size, eta_minutes, depends, \
         note, reviewer, called_ts, expires_ts, phase_ts, ordered_ts, updated_ts, async_review, async_settled_ts, \
         ci_override_head, ci_override_checks, default_base",
    ),
    (
        "jobs_dead",
        JOBS_DEAD_JOB_ID,
        // F26's repair, in the projection: the old column is `TEXT NOT NULL`, so a value that is not an integer's own
        // text becomes no id at all, and the one that is becomes the integer it names.
        "id, CASE WHEN job_id IS NULL OR CAST(CAST(job_id AS INTEGER) AS TEXT) = job_id \
         THEN CAST(job_id AS INTEGER) ELSE NULL END, type, payload, enqueued, dead, error",
    ),
    ("session_names", SESSION_NAMES_BINARY, "name"),
];

/// The indexes step 102's rebuilds dropped, under the same names. The two on `sessions` are not step 24's constants:
/// step 97 (a later shipped step) rebuilt `sessions_instance` over every singleton profile, and a rebuild of
/// `sessions` drops whatever index sits on it, so recreating step 24's narrow text here would undo step 97.
const CONSTRAINT_GAP_INDEXES: &str = "
    CREATE INDEX subject_notes_by_subject ON subject_notes(workspace, slug, ts);
    CREATE UNIQUE INDEX subject_alerts_open ON subject_alerts(workspace, slug, kind) WHERE cleared_ts IS NULL;
    CREATE UNIQUE INDEX merge_slot_pr ON merge_slot (workspace, repo, pr)
        WHERE pr IS NOT NULL AND state IN ('preparing','ready','called','expired');
    CREATE INDEX merge_slot_state ON merge_slot (workspace, state);
    CREATE UNIQUE INDEX task_links_pr ON task_links (workspace, repo, pr) WHERE pr IS NOT NULL;
    CREATE UNIQUE INDEX task_links_slot ON task_links (workspace, slot_no) WHERE slot_no IS NOT NULL;
    CREATE INDEX task_links_slug ON task_links (workspace, slug);";

/// `facts.body` as step 1 wrote it, and the same column with step 102's CHECK: one row whose body is not JSON fails
/// the whole fold and replay (`state::facts::facts_of`), so it cannot be written.
const FACTS_BODY_BEFORE: &str =
    "body TEXT NOT NULL DEFAULT '{}',\n        UNIQUE (workspace, subject, kind, key)";
const FACTS_BODY_AFTER: &str = "body TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(body)),\n        UNIQUE (workspace, subject, kind, key)";

/// A `cron_schedule.job_id` or `cron_changes.job_id` as its parts, at its last `#`
/// (`overlord::cron::scheduler::split_id`'s rule, which `cron name … must not contain '#'` kept unambiguous): with
/// no `#`, the whole id is the name.
fn split_job_id(id: &str) -> (&str, &str) {
    id.rsplit_once('#').unwrap_or(("", id))
}

/// Step 102's `cron_schedule`: the stored fire times are read as parts and written back under the cron's own
/// `(workspace, name)` (`cron_schedule_parts`).
fn cron_schedule_parts(c: &Connection) -> rusqlite::Result<()> {
    let stored: Vec<(String, String, Option<f64>)> = c
        .prepare("SELECT job_id, schedule, next_run FROM cron_schedule")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    c.execute_batch(CRON_SCHEDULE_PARTS)?;
    for (id, schedule, next_run) in stored {
        let (workspace, name) = split_job_id(&id);
        c.execute(
            "INSERT OR REPLACE INTO cron_schedule_new (workspace, name, schedule, next_run) VALUES (?,?,?,?)",
            rusqlite::params![workspace, name, schedule, next_run],
        )?;
    }
    c.execute_batch(
        "DROP TABLE cron_schedule;
         ALTER TABLE cron_schedule_new RENAME TO cron_schedule;",
    )
}

/// Step 102's `cron_changes`: every pending change keeps its id and its place in the feed, named by its parts. A
/// change for a cron that is gone is kept — the applier drops the job it names.
fn cron_changes_parts(c: &Connection) -> rusqlite::Result<()> {
    let seq: Option<i64> = c
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name = 'cron_changes'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let stored: Vec<(i64, String)> = c
        .prepare("SELECT id, job_id FROM cron_changes")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    c.execute_batch(CRON_CHANGES_PARTS)?;
    for (id, job_id) in stored {
        let (workspace, name) = split_job_id(&job_id);
        c.execute(
            "INSERT INTO cron_changes_new (id, workspace, name) VALUES (?,?,?)",
            rusqlite::params![id, workspace, name],
        )?;
    }
    c.execute_batch(
        "DROP TABLE cron_changes;
         ALTER TABLE cron_changes_new RENAME TO cron_changes;",
    )?;
    if let Some(seq) = seq {
        c.execute(
            "DELETE FROM sqlite_sequence WHERE name = 'cron_changes'",
            [],
        )?;
        c.execute(
            "INSERT INTO sqlite_sequence (name, seq) VALUES ('cron_changes', ?)",
            [seq],
        )?;
    }
    Ok(())
}

/// Step 102 (`overlord-db-deep-review`): the constraints the code already relies on and the schema did not state. The
/// repairs first ([`CONSTRAINT_GAP_REPAIRS`]), then the rebuilds ([`CONSTRAINT_GAP_REBUILDS`]) and the two cron
/// tables, whose stored id is split into the parts it concatenated, then the `watchers.session` rename, the indexes
/// the rebuilds dropped, and the `facts` CHECK in place.
///
/// Declined here, with the measurement in the pull request: `merge_slot_pr`'s predicate (its four live states are
/// what "one live slot per pull request" means, and history legitimately keeps a merged slot's pull request),
/// `jobs_dead`'s foreign key (a dead letter outlives its job by construction) and `facts`' foreign key and `kind`
/// CHECK (an upgrade fact is overlord-wide, `workspace = ''`, and a kind list would need editing on every new kind).
fn constraint_gaps_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(CONSTRAINT_GAP_REPAIRS)?;
    for (table, columns, select) in CONSTRAINT_GAP_REBUILDS {
        rebuild(c, table, columns, select)?;
    }
    cron_schedule_parts(c)?;
    cron_changes_parts(c)?;
    c.execute_batch("ALTER TABLE watchers RENAME COLUMN session TO session_file")?;
    // `sessions_main` is step 24's own text; `sessions_instance` is step 97's widened form; `sessions_live_instance` is
    // step 100's, which a later shipped step created on the table this rebuilds (see [`CONSTRAINT_GAP_INDEXES`]).
    c.execute_batch(&format!(
        "{SESSIONS_MAIN};\n\
         CREATE UNIQUE INDEX sessions_instance ON sessions(workspace, profile, COALESCE(instance, ''))\n\
           WHERE retired_ts IS NULL AND profile IN {SINGLETON_PROFILES};\n\
         {SESSIONS_LIVE_INSTANCE}\n\
         {CONSTRAINT_GAP_INDEXES}"
    ))?;
    edit_table_sql(c, "facts", FACTS_BODY_BEFORE, FACTS_BODY_AFTER, 102)
}

/// The levels a model selector's `:level` suffix names (`overlord::model::thinking::ThinkingLevel`), in its order.
const SELECTOR_LEVELS: [&str; 9] = [
    "inherit", "off", "minimal", "low", "medium", "high", "xhigh", "max", "auto",
];

/// The level a selector's suffix names as `ThinkingLevel::parse` reads it: a whole name, or a unique prefix of 2+
/// characters of one other than `auto`.
fn selector_level(suffix: &str) -> Option<&'static str> {
    if let Some(level) = SELECTOR_LEVELS.iter().find(|l| **l == suffix) {
        return Some(level);
    }
    if suffix.chars().count() < 2 {
        return None;
    }
    let mut matches = SELECTOR_LEVELS
        .iter()
        .filter(|l| **l != "auto" && l.starts_with(suffix));
    match (matches.next(), matches.next()) {
        (Some(level), None) => Some(level),
        _ => None,
    }
}

/// A stored model selector split into its `provider/id` and its effort: `p/m:high` is (`p/m`, `high`), `p/m` and
/// `p/m:inherit` are (`p/m`, none), a suffix that names no level stays in the id. None for an empty selector.
fn split_selector(selector: &str) -> Option<(String, Option<&'static str>)> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let colon = selector
        .rfind(':')
        .filter(|c| selector.rfind('/').is_none_or(|slash| *c > slash));
    let Some((id, level)) = colon.and_then(|c| {
        let level = selector_level(selector.get(c + 1..)?)?;
        Some((selector.get(..c)?, level))
    }) else {
        return Some((selector.to_owned(), None));
    };
    Some((id.to_owned(), (level != "inherit").then_some(level)))
}

/// Step 93 ([`MIGRATIONS`]' comment): the table, the main session's model and the three stored role models moved into
/// it, then the old homes gone. An empty stored `sweeper.model` ran the sweeper on the workspace's model, so it becomes
/// a row naming none; an empty reviewers' or orchestrator's one needs no row.
fn role_models_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE role_models (
            workspace TEXT NOT NULL REFERENCES workspaces(key),
            role TEXT NOT NULL,
            model TEXT,
            effort TEXT,
            set_ts REAL NOT NULL,
            PRIMARY KEY (workspace, role)
        );",
    )?;
    let mut moved: Vec<(String, &str, String, f64)> = Vec::new();
    {
        let mut stmt =
            c.prepare("SELECT key, model, updated_ts FROM workspaces WHERE model IS NOT NULL")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
            ))
        })?;
        for row in rows {
            let (key, model, ts) = row?;
            moved.push((key, "lead", model, ts));
        }
        let mut stmt = c.prepare(
            "SELECT workspace, id, value, updated_ts FROM settings
              WHERE id IN ('reviewers.model', 'orchestrator.model', 'sweeper.model')",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
            ))
        })?;
        for row in rows {
            let (key, id, value, ts) = row?;
            let role = match id.as_str() {
                "reviewers.model" => "reviewer",
                "orchestrator.model" => "orchestrator",
                _ => "sweeper",
            };
            if role == "sweeper" || !value.trim().is_empty() {
                moved.push((key, role, value, ts));
            }
        }
    }
    for (key, role, selector, ts) in moved {
        let (model, effort) = split_selector(&selector).map_or((None, None), |(m, e)| (Some(m), e));
        c.execute(
            "INSERT INTO role_models (workspace, role, model, effort, set_ts) VALUES (?, ?, ?, ?, ?)",
            rusqlite::params![key, role, model, effort, ts],
        )?;
    }
    c.execute_batch(
        "DELETE FROM settings WHERE id IN ('reviewers.model', 'orchestrator.model', 'sweeper.model');
         ALTER TABLE workspaces DROP COLUMN model;",
    )
}

/// When Les-Sherpas/oh-my-pi (GitHub id 1488753519) was renamed oh-my-pi-archive and the public fork (id 1492117122)
/// took its name: 2026-12-12T12:27:19Z. The archive was deleted after.
const OMP_RENAMED_TS: f64 = 1_797_078_439.0;

/// Step 84: what overlord recorded of Les-Sherpas/oh-my-pi before [`OMP_RENAMED_TS`] is the archive's, now deleted:
/// its links (dated by their merge slot's order, else by the ticket history's `pr_opened` entry, written when the link
/// was first recorded, else by their last read) move to oh-my-pi-archive with the archive's id, and so do the merge
/// slots, trains, reviews, review requests, head facts and admin-merge rows dated before, each in the case its row
/// spelled the name. A row the archive's name already holds keeps it; a link that could not move is dropped, never left
/// under the fork's name, and any other row stays where it was.
fn move_omp_archive(c: &Connection) -> rusqlite::Result<()> {
    const ARCHIVE: &str = "CASE WHEN repo = lower(repo) THEN 'les-sherpas/oh-my-pi-archive' \
                           ELSE 'Les-Sherpas/oh-my-pi-archive' END";
    const NAMED: &str = "lower(repo) = 'les-sherpas/oh-my-pi'";
    let ts = OMP_RENAMED_TS;
    let archived = format!(
        "{NAMED} AND pr IS NOT NULL
         AND COALESCE((SELECT q.ordered_ts FROM merge_slot q WHERE q.workspace = task_links.workspace
                         AND q.slot_no = task_links.slot_no),
                      (SELECT min(h.ts) FROM ticket_history h WHERE h.workspace = task_links.workspace
                         AND h.slug = task_links.slug AND h.source = 'pr_opened:les-sherpas/oh-my-pi:' || task_links.pr),
                      seen_ts) < {ts}"
    );
    c.execute_batch(&format!(
        "UPDATE OR IGNORE task_links SET repo = {ARCHIVE}, repo_id = 1488753519 WHERE {archived};
         DELETE FROM task_link_checks WHERE link_id IN (SELECT link_id FROM task_links WHERE {archived});
         DELETE FROM task_links WHERE {archived};
         UPDATE OR IGNORE merge_slot SET repo = {ARCHIVE} WHERE {NAMED} AND ordered_ts < {ts};
         UPDATE OR IGNORE merge_train_member SET repo = {ARCHIVE} WHERE {NAMED} AND train_id IN (
           SELECT id FROM merge_train WHERE {NAMED} AND created_ts < {ts});
         UPDATE OR IGNORE merge_train SET repo = {ARCHIVE} WHERE {NAMED} AND created_ts < {ts};
         UPDATE OR IGNORE merge_reviews SET repo = {ARCHIVE} WHERE {NAMED} AND ts < {ts};
         UPDATE OR IGNORE review_requests SET repo = {ARCHIVE} WHERE {NAMED} AND created_ts < {ts};
         UPDATE OR IGNORE merge_head_facts SET repo = {ARCHIVE} WHERE {NAMED} AND ts < {ts};
         UPDATE OR IGNORE admin_merge_grant SET repo = {ARCHIVE} WHERE {NAMED} AND granted_ts < {ts};
         UPDATE OR IGNORE admin_merge_event SET repo = {ARCHIVE} WHERE {NAMED} AND ts < {ts};"
    ))
}

/// Step 72: each stored `sessions.skills.<profile>` row of a profile but the documentalist gains `-research` and
/// `-cite-or-refuse` unless it already lists them. What the user configured stays: an allow list or another denial is
/// kept, and a deny entry wins over an allow one, so a list that already allowed them no longer loads them. An unset
/// row is not touched: its default (`session_access::skills_default`) holds the two denials.
fn deny_documentalist_skills(c: &Connection) -> rusqlite::Result<()> {
    const DENIED: [&str; 2] = ["-research", "-cite-or-refuse"];
    let rows: Vec<(String, String, String)> = c
        .prepare(
            "SELECT workspace, id, value FROM settings WHERE id IN (
                'sessions.skills.worker', 'sessions.skills.reviewer',
                'sessions.skills.orchestrator', 'sessions.skills.sweeper')",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (workspace, id, value) in rows {
        let mut entries: Vec<&str> = value
            .split(',')
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .collect();
        for denied in DENIED {
            if !entries.contains(&denied) {
                entries.push(denied);
            }
        }
        c.execute(
            "UPDATE settings SET value = ?1 WHERE workspace = ?2 AND id = ?3",
            rusqlite::params![entries.join(","), workspace, id],
        )?;
    }
    Ok(())
}

/// The `merge.auto-merge` row a workspace's note on step 71 is kept under: the line the board shows once.
const AUTO_MERGE_MIGRATED: &str = "merge.auto-merge.migrated";

/// Whether `name` (`owner/repo`, any case) is one of `patterns` (`owner/repo` or `owner/*`).
fn listed(patterns: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    patterns
        .split(',')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .any(|p| match p.strip_suffix('*') {
            Some(prefix) if prefix.ends_with('/') => name.starts_with(prefix),
            _ => name == p,
        })
}

/// Step 71, per workspace. A lane counts as on when its `merge.enabled.<repo>#<base>` row says `on`, or when it has no
/// row and `merge.default-off` does not list its repository (the lane's default). Any lane on gives `ask`, the safe
/// choice: the user's yes then stands in for the switch; no lane on, `no`. A workspace that has an option already keeps
/// it. A repo's stored account joins `github.accounts` unless that already names its owner; a stored method has no
/// owner-level home and goes (the method is read from GitHub at each call). A second run finds no lane rows and
/// changes nothing.
fn auto_merge_step(c: &Connection) -> rusqlite::Result<()> {
    let workspaces: Vec<String> = c
        .prepare("SELECT key FROM workspaces")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for ws in workspaces {
        let setting = |id: &str| -> rusqlite::Result<Option<String>> {
            c.query_row(
                "SELECT value FROM settings WHERE workspace = ?1 AND id = ?2",
                [&ws, id],
                |r| r.get(0),
            )
            .optional()
        };
        let pairs = |prefix: &str| -> rusqlite::Result<Vec<(String, String)>> {
            let all: Vec<(String, String)> = c
                .prepare("SELECT id, value FROM settings WHERE workspace = ?1 ORDER BY id")?
                .query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(all
                .into_iter()
                .filter_map(|(id, value)| Some((id.strip_prefix(prefix)?.to_owned(), value)))
                .collect())
        };
        let default_off = setting("merge.default-off")?.unwrap_or_default();
        let switches = pairs("merge.enabled.")?;
        let overrides = pairs("merge.repo.")?;
        let lanes: Vec<(String, String)> = c
            .prepare("SELECT repo, base FROM lane_facts WHERE workspace = ?1 ORDER BY repo")?
            .query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let switch_of = |lane: &str| {
            switches
                .iter()
                .find(|(id, _)| id.eq_ignore_ascii_case(lane))
                .map(|(_, v)| v.as_str())
        };
        let mut any_on = switches.iter().any(|(_, v)| v == "on");
        for (repo, base) in &lanes {
            if switch_of(&format!("{repo}#{base}")).is_none() && !listed(&default_off, repo) {
                any_on = true;
            }
        }
        let had_lanes = !lanes.is_empty() || !switches.is_empty() || !overrides.is_empty();
        let existing = setting("merge.auto-merge")?;
        let chosen = existing
            .clone()
            .unwrap_or_else(|| (if any_on { "ask" } else { "no" }).to_owned());
        let mut accounts = setting("github.accounts")?.unwrap_or_default();
        let mut moved = Vec::new();
        let mut dropped_methods = 0;
        for (id, value) in &overrides {
            if let Some(repo) = id.strip_suffix(".account") {
                let owner = repo.split('/').next().unwrap_or("");
                let named = accounts.split(',').any(|e| {
                    e.split_once('=')
                        .is_some_and(|(o, _)| o.trim().eq_ignore_ascii_case(owner))
                });
                if !owner.is_empty() && !value.is_empty() && !named {
                    if !accounts.trim().is_empty() {
                        accounts.push(',');
                    }
                    accounts.push_str(owner);
                    accounts.push('=');
                    accounts.push_str(value);
                    moved.push(format!("{owner}={value}"));
                }
            } else if id.ends_with(".method") {
                dropped_methods += 1;
            }
        }
        c.execute(
            "UPDATE OR IGNORE settings SET id = 'merge.deploys' WHERE workspace = ?1 AND id = 'merge.default-off'",
            [&ws],
        )?;
        c.execute(
            "DELETE FROM settings WHERE workspace = ?1 AND (id = 'merge.default-off'
                OR substr(id, 1, 14) = 'merge.enabled.' OR substr(id, 1, 11) = 'merge.repo.')",
            [&ws],
        )?;
        if !had_lanes {
            continue;
        }
        c.execute(
            "INSERT OR IGNORE INTO settings (workspace, id, value, updated_ts) VALUES (?1, 'merge.auto-merge', ?2,
                CAST(strftime('%s', 'now') AS REAL))",
            [&ws, &chosen],
        )?;
        if !moved.is_empty() {
            c.execute(
                "INSERT INTO settings (workspace, id, value, updated_ts) VALUES (?1, 'github.accounts', ?2,
                    CAST(strftime('%s', 'now') AS REAL))
                 ON CONFLICT (workspace, id) DO UPDATE SET value = excluded.value, updated_ts = excluded.updated_ts",
                [&ws, &accounts],
            )?;
        }
        {
            let line = format!(
                "The merge lanes were replaced by one option: auto-merge is now `{chosen}` ({}). {}{}",
                if existing.is_some() {
                    "it was already set"
                } else if any_on {
                    "a lane was on, so the safe choice is to ask before each call"
                } else {
                    "no lane was on"
                },
                if moved.is_empty() {
                    String::from("No account moved to github.accounts.")
                } else {
                    format!("Moved to github.accounts: {}.", moved.join(", "))
                },
                if dropped_methods == 0 {
                    String::new()
                } else {
                    format!(
                        " {dropped_methods} stored merge method(s) dropped: the method is read from GitHub."
                    )
                }
            );
            tracing::info!("migration 71: workspace {ws}: {line}");
            c.execute(
                "INSERT OR REPLACE INTO settings (workspace, id, value, updated_ts) VALUES (?1, ?2, ?3,
                    CAST(strftime('%s', 'now') AS REAL))",
                rusqlite::params![ws, AUTO_MERGE_MIGRATED, line],
            )?;
        }
    }
    c.execute_batch(
        "DROP TABLE lane_facts;
         ALTER TABLE merge_slot ADD COLUMN default_base TEXT NOT NULL DEFAULT '';",
    )
}

/// Step 64: every row naming repository `from` names `to`: the repo columns of the lane, slot, train, review, ticket
/// and admin-merge tables, `waits.target` (`<repo>#<n>` or a pull request URL, stored lowercase), `subjects.pr_url`
/// and the settings ids spelling it (`merge.enabled.<repo>#<base>`, `merge.repo.<repo>.<key>`). Each match is on the
/// whole name, so `spare-cycles/overlord-skills` stays where it is. A row already under `to` wins over the one renamed
/// into it, which stays under `from` (for a setting, goes); a second run changes nothing.
fn move_repo(from: &str, to: &str) -> String {
    let tables = [
        "lane_facts",
        "merge_reviews",
        "review_requests",
        "subjects",
        "merge_head_facts",
        "ticket_prs",
        "merge_train",
        "merge_slot",
        "merge_train_member",
        "admin_merge_grant",
        "admin_merge_event",
    ];
    let repo_columns = tables
        .iter()
        .map(|table| {
            format!(
                "UPDATE OR IGNORE {table} SET repo = '{to}' WHERE lower(repo) = lower('{from}');"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let (lfrom, lto, n) = (from.to_lowercase(), to.to_lowercase(), from.len() + 2);
    format!(
        "{repo_columns}
         UPDATE OR IGNORE waits SET target = '{lto}#' || substr(target, {n})
          WHERE lower(substr(target, 1, {n} - 1)) = '{lfrom}#';
         UPDATE OR IGNORE waits SET target = replace(target, 'github.com/{lfrom}/', 'github.com/{lto}/')
          WHERE instr(target, 'github.com/{lfrom}/') > 0;
         UPDATE subjects SET pr_url = replace(pr_url, 'github.com/{from}/', 'github.com/{to}/')
          WHERE instr(pr_url, 'github.com/{from}/') > 0;
         UPDATE OR IGNORE settings SET id = replace(replace(id, '.{from}#', '.{to}#'), '.{from}.', '.{to}.')
          WHERE instr(id, '.{from}#') > 0 OR instr(id, '.{from}.') > 0;
         DELETE FROM settings WHERE instr(id, '.{from}#') > 0 OR instr(id, '.{from}.') > 0;"
    )
}

/// Step 59: `soul` becomes `lead` where a profile is stored, and the `soul` prompt override becomes the Lead
/// Personality's. `sessions`' two CHECKs are edited in place first (SQLite revalidates no row), then its rows follow.
fn lead_step(c: &Connection) -> rusqlite::Result<()> {
    edit_table_sql(
        c,
        "sessions",
        "profile IN ('soul',",
        "profile IN ('lead',",
        59,
    )?;
    edit_table_sql(c, "sessions", "profile = 'soul'", "profile = 'lead'", 59)?;
    c.execute_batch(
        "UPDATE sessions SET profile = 'lead' WHERE profile = 'soul';
         UPDATE OR IGNORE settings SET id = 'sessions.mcp.lead' WHERE id = 'sessions.mcp.soul';
         UPDATE OR IGNORE settings SET id = 'sessions.skills.lead' WHERE id = 'sessions.skills.soul';
         DELETE FROM settings WHERE id IN ('sessions.mcp.soul', 'sessions.skills.soul');
         UPDATE OR IGNORE prompt_overrides SET id = 'lead-personality' WHERE id = 'soul';
         DELETE FROM prompt_overrides WHERE id = 'soul';",
    )
}

/// Step 61: `merge_slot`'s CI columns and `supervisor_pushes.kind` admitting `ci-red`.
fn ci_red_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "ALTER TABLE merge_slot ADD COLUMN ci_head TEXT;
         ALTER TABLE merge_slot ADD COLUMN ci_red TEXT;
         ALTER TABLE merge_slot ADD COLUMN ci_pending INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE merge_slot ADD COLUMN ci_red_since REAL;
         ALTER TABLE merge_slot ADD COLUMN ci_override_head TEXT;
         ALTER TABLE merge_slot ADD COLUMN ci_override_checks TEXT;",
    )?;
    edit_table_sql(
        c,
        "supervisor_pushes",
        "'ship','blocked','stalled','stalled-again'))",
        "'ship','blocked','stalled','stalled-again','ci-red'))",
        61,
    )
}

/// The longest pin title, in UTF-16 units: `overlord::pins::TITLE_MAX`, which a step may not import.
const PIN_TITLE_MAX: usize = 80;

/// `text` clipped to [`PIN_TITLE_MAX`] units, ending in `…` when it was cut.
fn clipped_title(text: &str) -> String {
    if text.encode_utf16().count() <= PIN_TITLE_MAX {
        return text.to_owned();
    }
    format!("{}…", slice_utf16(text, PIN_TITLE_MAX - 1).trim_end())
}

/// The title and body of a note that has only `text`: its leading `**headline**` and what follows it, else its first
/// sentence and the whole text (nothing, when the sentence is all of it).
fn note_title_and_body(text: &str) -> (String, String) {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("**")
        && let Some(end) = rest.find("**")
    {
        let headline = rest[..end].trim().trim_end_matches(':').trim_end();
        if !headline.is_empty()
            && !headline.contains('\n')
            && headline.encode_utf16().count() <= PIN_TITLE_MAX
        {
            return (headline.to_owned(), rest[end + 2..].trim().to_owned());
        }
    }
    let first_line = text.lines().next().unwrap_or_default();
    let line = first_line.trim_start_matches(['#', '-', '*', ' ', '\t']);
    let end = line
        .char_indices()
        .find(|&(at, c)| {
            matches!(c, '.' | '!' | '?')
                && line[at + c.len_utf8()..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
        })
        .map_or(line.len(), |(at, c)| at + c.len_utf8());
    let sentence = line[..end].trim();
    let title = clipped_title(sentence.trim_end_matches('.'));
    let bare = |s: &str| s.trim_end_matches(['.', '!', '?']).trim_end().to_owned();
    let whole = bare(&title) == bare(text);
    (
        title,
        if whole {
            String::new()
        } else {
            text.to_owned()
        },
    )
}

fn pin_titles_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("ALTER TABLE pins ADD COLUMN title TEXT NOT NULL DEFAULT ''")?;
    let rows = c
        .prepare("SELECT workspace, id, kind, text FROM pins")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (workspace, id, kind, text) in rows {
        let (title, body) = if kind == "doc" {
            (text.trim().to_owned(), String::new())
        } else {
            note_title_and_body(&text)
        };
        let title = if title.is_empty() {
            "Note".to_owned()
        } else {
            title
        };
        c.execute(
            "UPDATE pins SET title=?, text=? WHERE workspace=? AND id=?",
            rusqlite::params![title, body, workspace, id],
        )?;
    }
    Ok(())
}

/// `text` without its trailing sentence punctuation and surrounding blanks, to compare a paragraph with a title.
fn without_closing_punctuation(text: &str) -> &str {
    text.trim()
        .trim_end_matches(['.', '!', '?', ':', ';', ',', '…'])
        .trim_end()
}

/// A note body minus its first paragraph when that paragraph is the title; `None` when it is not.
fn body_without_title(title: &str, body: &str) -> Option<String> {
    let body = body.trim();
    let (first, rest) = body.split_once("\n\n").unwrap_or((body, ""));
    let title = without_closing_punctuation(title);
    (!title.is_empty() && without_closing_punctuation(first) == title)
        .then(|| rest.trim().to_owned())
}

fn pin_body_without_title_step(c: &Connection) -> rusqlite::Result<()> {
    let rows = c
        .prepare("SELECT workspace, id, title, text FROM pins WHERE kind = 'note' AND text <> ''")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (workspace, id, title, text) in rows {
        if let Some(body) = body_without_title(&title, &text) {
            c.execute(
                "UPDATE pins SET text=? WHERE workspace=? AND id=?",
                rusqlite::params![body, workspace, id],
            )?;
        }
    }
    Ok(())
}

/// The `merge_slot` table (step 55): one slot a session ordered for a pull request it will open. `slot_no` is the
/// order id every surface shows (`#452`), per workspace, from 1. `pr` and `head_sha` are absent until the pull request
/// is attached. `areas` is a JSON array of path prefixes, `depends` of slot numbers; `size` and `eta_minutes` are what
/// the plan reads.
pub const MERGE_SLOT_TABLE: &str = "CREATE TABLE merge_slot (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slot_no INTEGER NOT NULL,
        repo TEXT NOT NULL,
        base TEXT NOT NULL,
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        pr INTEGER,
        head_sha TEXT NOT NULL DEFAULT '',
        state TEXT NOT NULL CHECK (state IN
            ('ordered','preparing','ready','called','merged','expired','cancelled')),
        areas TEXT NOT NULL DEFAULT '[]',
        size TEXT NOT NULL DEFAULT 'medium' CHECK (size IN ('small','medium','large')),
        eta_minutes INTEGER,
        depends TEXT NOT NULL DEFAULT '[]',
        note TEXT,
        reviewer TEXT,
        called_ts REAL,
        expires_ts REAL,
        phase_ts REAL,
        ordered_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        async_review INTEGER NOT NULL DEFAULT 0,
        async_settled_ts REAL,
        PRIMARY KEY (workspace, slot_no)
    )";

/// One live slot per pull request: a slot holds its pull request from the attach until it merged or was cancelled (an
/// expired one included: its session requeues it rather than ordering another).
pub const MERGE_SLOT_INDEXES: &str = "
    CREATE UNIQUE INDEX merge_slot_pr ON merge_slot (workspace, repo, pr)
      WHERE pr IS NOT NULL AND state IN ('preparing','ready','called','expired');
    CREATE INDEX merge_slot_state ON merge_slot (workspace, state);";

/// `merge_event` as step 55 rebuilds it: an event belongs to its slot (`slot_no`), which may have no pull request yet,
/// so the repository and number are read through the slot instead of being copied here.
pub const MERGE_EVENT_COLUMNS: &str = "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL,
        slot_no INTEGER NOT NULL,
        ts REAL NOT NULL,
        kind TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT ''
    )";

/// `merge_train_member` as step 55 rebuilds it: a carriage is a slot (`slot_no`), not a pull request, since a train
/// carries slots that may not have one yet. `landed_sha` and `landed_ts` remember what landed its patch.
pub const MERGE_TRAIN_MEMBER_SLOT_COLUMNS: &str = "(
        workspace TEXT NOT NULL, repo TEXT NOT NULL, train_id INTEGER NOT NULL, slot_no INTEGER NOT NULL,
        pos INTEGER NOT NULL, head_sha TEXT NOT NULL, added_ts REAL NOT NULL, ended_ts REAL, outcome TEXT,
        landed_sha TEXT, landed_ts REAL,
        PRIMARY KEY (workspace, train_id, slot_no)
    )";

/// A slot is carried by one train at a time.
pub const MERGE_TRAIN_MEMBER_ACTIVE_SLOT: &str = "CREATE UNIQUE INDEX merge_train_member_active ON merge_train_member (workspace, slot_no) WHERE ended_ts IS NULL";

/// Step 55: `merge_ticket` gives way to `merge_slot`. Tickets map by state (`requested` and `carried` to `ready`,
/// `granted` to `called`, `merged` to `merged`, `closed`/`withdrawn` to `cancelled`, `expired`/`revoked` to `expired`),
/// slots are numbered per workspace in ticket age order, events and carriages are rekeyed by their slot, a train learns
/// the slot of its pull request, and a pull request a ticket claimed through its merge ticket is claimed through its slot.
/// An event or carriage whose pull request has no `merge_ticket` row (a ticket row long gone) has no slot to belong to
/// and is dropped with the table.
fn merge_slot_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(MERGE_SLOT_TABLE)?;
    c.execute_batch(MERGE_SLOT_INDEXES)?;
    c.execute_batch(
        "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, note, reviewer,
                                 called_ts, expires_ts, phase_ts, ordered_ts, updated_ts, async_review,
                                 async_settled_ts)
         SELECT workspace,
                ROW_NUMBER() OVER (PARTITION BY workspace ORDER BY requested_ts, repo, pr),
                repo, base, slug, session, pr, head_sha,
                CASE state
                    WHEN 'granted' THEN 'called'
                    WHEN 'merged' THEN 'merged'
                    WHEN 'closed' THEN 'cancelled'
                    WHEN 'withdrawn' THEN 'cancelled'
                    WHEN 'expired' THEN 'expired'
                    WHEN 'revoked' THEN 'expired'
                    ELSE 'ready'
                END,
                note, reviewer, granted_ts, expires_ts, phase_ts, requested_ts, updated_ts, async_review,
                async_settled_ts
           FROM merge_ticket",
    )?;
    c.execute_batch(&format!(
        "CREATE TEMP TABLE kept_merge_event AS
             SELECT e.id AS id, e.workspace AS workspace, s.slot_no AS slot_no, e.ts AS ts, e.kind AS kind,
                    e.detail AS detail
               FROM merge_event e
               JOIN merge_slot s ON s.workspace = e.workspace AND s.pr = e.pr AND lower(s.repo) = lower(e.repo);
         DROP TABLE merge_event;
         CREATE TABLE \"merge_event\" {MERGE_EVENT_COLUMNS};
         INSERT INTO merge_event SELECT * FROM temp.kept_merge_event;
         DROP TABLE temp.kept_merge_event;"
    ))?;
    c.execute_batch(&format!(
        "CREATE TEMP TABLE kept_merge_train_member AS
             SELECT m.workspace AS workspace, m.repo AS repo, m.train_id AS train_id, s.slot_no AS slot_no,
                    m.pos AS pos, m.head_sha AS head_sha, m.added_ts AS added_ts, m.ended_ts AS ended_ts,
                    m.outcome AS outcome, m.landed_sha AS landed_sha, m.landed_ts AS landed_ts
               FROM merge_train_member m
               JOIN merge_slot s ON s.workspace = m.workspace AND s.pr = m.pr AND lower(s.repo) = lower(m.repo);
         DROP TABLE merge_train_member;
         CREATE TABLE \"merge_train_member\" {MERGE_TRAIN_MEMBER_SLOT_COLUMNS};
         INSERT INTO merge_train_member SELECT * FROM temp.kept_merge_train_member;
         DROP TABLE temp.kept_merge_train_member;"
    ))?;
    c.execute_batch(
        "ALTER TABLE merge_train ADD COLUMN slot_no INTEGER;
         UPDATE merge_train SET slot_no = (
             SELECT s.slot_no FROM merge_slot s
              WHERE s.workspace = merge_train.workspace AND s.pr = merge_train.train_pr
                AND lower(s.repo) = lower(merge_train.repo))
          WHERE train_pr IS NOT NULL;
         UPDATE ticket_prs SET how = 'merge-slot' WHERE how = 'merge-ticket';
         DROP TABLE merge_ticket;",
    )?;
    c.execute_batch(MERGE_TRAIN_MEMBER_ACTIVE_SLOT)
}

/// The `scout_unclear` table (step 40): a message a scan's judge found unclear, cited as a todo cites one, with an
/// excerpt of its text and the judge's reason; the user makes it a todo or dismisses it, else it expires.
pub const SCOUT_UNCLEAR_TABLE: &str = "CREATE TABLE scout_unclear (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        channel TEXT NOT NULL,
        msg_id TEXT NOT NULL,
        permalink TEXT,
        sender TEXT,
        msg_ts REAL,
        chat TEXT,
        excerpt TEXT NOT NULL,
        reason TEXT NOT NULL,
        ts REAL NOT NULL,
        UNIQUE (workspace, channel, msg_id)
    )";

/// Step 42's tables and columns.
const MERGE_FLOW: &str = "
    ALTER TABLE merge_ticket ADD COLUMN async_review INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE merge_ticket ADD COLUMN async_settled_ts REAL;
    ALTER TABLE merge_reviews ADD COLUMN severe INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE merge_head_facts (
        workspace TEXT NOT NULL, repo TEXT NOT NULL, pr INTEGER NOT NULL, sha TEXT NOT NULL,
        patch_id TEXT NOT NULL, files TEXT NOT NULL, changed_lines INTEGER NOT NULL, ts REAL NOT NULL,
        PRIMARY KEY (workspace, repo, pr, sha)
    );
    CREATE INDEX merge_head_facts_patch ON merge_head_facts (workspace, repo, pr, patch_id);";

/// The `experiment_assignments` table (step 43): a ticket's arm in an experiment, `excluded` with its reason when the
/// experiment could not take it.
pub const EXPERIMENT_ASSIGNMENTS_TABLE: &str = "CREATE TABLE experiment_assignments (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        experiment TEXT NOT NULL,
        slug TEXT NOT NULL,
        arm TEXT NOT NULL CHECK (arm IN ('control','treatment','excluded')),
        reason TEXT NOT NULL DEFAULT '',
        session TEXT,
        assigned_ts REAL NOT NULL,
        PRIMARY KEY (workspace, experiment, slug)
    )";

/// A session's assignments (step 43).
pub const EXPERIMENT_ASSIGNMENTS_BY_SESSION: &str =
    "CREATE INDEX experiment_assignments_by_session ON experiment_assignments(workspace, session)";

/// The `merge_train_member` table (step 45): the pull requests a train's ticket carries, in the order the train merged
/// them on, with the head each had then. A row is active until `ended_ts`: its `outcome` says how it ended (`dropped`,
/// `merged`, `merged-outside`, `closed-outside`, `head-moved`, `dissolved`).
pub const MERGE_TRAIN_MEMBER_TABLE: &str = "CREATE TABLE merge_train_member (
        workspace TEXT NOT NULL, repo TEXT NOT NULL, train_pr INTEGER NOT NULL, pr INTEGER NOT NULL,
        pos INTEGER NOT NULL, head_sha TEXT NOT NULL, added_ts REAL NOT NULL, ended_ts REAL, outcome TEXT,
        PRIMARY KEY (workspace, repo, train_pr, pr)
    )";

/// A pull request is carried by one train at a time.
pub const MERGE_TRAIN_MEMBER_ACTIVE: &str = "CREATE UNIQUE INDEX merge_train_member_active ON merge_train_member (workspace, repo, pr) WHERE ended_ts IS NULL";

/// The `merge_train` table (step 49): one merge train, from the moment its driver declares it (`assembling`, no pull
/// request yet), through its pull request being requested (`live`), to its merge (`merged`) or its end (`ended`).
/// `train_pr` stays NULL while the train has none; `driver` is the session that declared it, so the panel can say who
/// is building it and whether that session is gone; `base` is the lane it merges into.
pub const MERGE_TRAIN_TABLE: &str = "CREATE TABLE merge_train (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL, repo TEXT NOT NULL, base TEXT NOT NULL, driver TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('assembling','live','merged','ended')),
        train_pr INTEGER, created_ts REAL NOT NULL, updated_ts REAL NOT NULL, ended_ts REAL, note TEXT
    )";

/// One train per pull request, and one declared train per driver in a lane (a driver declares one train per lane).
pub const MERGE_TRAIN_INDEXES: &str = "
    CREATE UNIQUE INDEX merge_train_pr ON merge_train (workspace, repo, train_pr) WHERE train_pr IS NOT NULL;
    CREATE UNIQUE INDEX merge_train_driver ON merge_train (workspace, repo, base, driver) WHERE state = 'assembling';";

/// The `merge_train_member` table as step 49 rebuilds it: a carriage hangs off its train's row (`train_id`), so one
/// belongs to a train whose pull request does not exist yet, and it remembers the commit that landed its patch
/// (`landed_sha`, `landed_ts`) once its train merged.
pub const MERGE_TRAIN_MEMBER_COLUMNS: &str = "(
        workspace TEXT NOT NULL, repo TEXT NOT NULL, train_id INTEGER NOT NULL, pr INTEGER NOT NULL,
        pos INTEGER NOT NULL, head_sha TEXT NOT NULL, added_ts REAL NOT NULL, ended_ts REAL, outcome TEXT,
        landed_sha TEXT, landed_ts REAL,
        PRIMARY KEY (workspace, train_id, pr)
    )";

/// Step 49: a merge train gets a row of its own (`merge_train`) so it is recorded and visible from the moment its
/// driver declares it, before its pull request exists; every carriage is tied to it (`merge_train_member.train_id`)
/// and remembers what landed it (`landed_sha`, `landed_ts`). Trains already recorded only by their pull request
/// (`merge_train_member.train_pr`) get a row each, `live` while they carry anything and `merged` otherwise, with no
/// driver or base (neither was recorded then).
fn merge_train_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(MERGE_TRAIN_TABLE)?;
    c.execute_batch(MERGE_TRAIN_INDEXES)?;
    c.execute_batch(
        "INSERT INTO merge_train (workspace, repo, base, driver, state, train_pr, created_ts, updated_ts)
         SELECT workspace, repo, '', '',
                CASE WHEN SUM(ended_ts IS NULL) > 0 THEN 'live' ELSE 'merged' END,
                train_pr, MIN(added_ts), MAX(added_ts)
         FROM merge_train_member GROUP BY workspace, repo, train_pr",
    )?;
    c.execute_batch(&format!(
        "CREATE TEMP TABLE kept_merge_train_member AS
             SELECT m.workspace AS workspace, m.repo AS repo, t.id AS train_id, m.pr AS pr, m.pos AS pos,
                    m.head_sha AS head_sha, m.added_ts AS added_ts, m.ended_ts AS ended_ts, m.outcome AS outcome,
                    NULL AS landed_sha, NULL AS landed_ts
             FROM merge_train_member m
             JOIN merge_train t ON t.workspace = m.workspace AND t.repo = m.repo AND t.train_pr = m.train_pr;
         DROP TABLE merge_train_member;
         CREATE TABLE \"merge_train_member\" {MERGE_TRAIN_MEMBER_COLUMNS};
         INSERT INTO merge_train_member SELECT * FROM temp.kept_merge_train_member;
         DROP TABLE temp.kept_merge_train_member;"
    ))?;
    c.execute_batch(MERGE_TRAIN_MEMBER_ACTIVE)
}

/// The `ticket_prs` table (step 46): a pull request belongs to the one work ticket that claimed it first. `how` says why
/// (`branch`, `marker`, `stack`, `merge-slot`, `recorded`; `merge-ticket` before step 55); `head_ref` is the branch a stacked pull request's base may
/// name; `state` is what GitHub said at `seen_ts`.
pub const TICKET_PRS_TABLE: &str = "CREATE TABLE ticket_prs (
        workspace TEXT NOT NULL, slug TEXT NOT NULL, repo TEXT NOT NULL, pr INTEGER NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('open','merged','closed')),
        head_ref TEXT NOT NULL, how TEXT NOT NULL, seen_ts REAL NOT NULL,
        PRIMARY KEY (workspace, repo, pr)
    ) WITHOUT ROWID";

/// A ticket's pull requests.
pub const TICKET_PRS_SLUG_INDEX: &str =
    "CREATE INDEX ticket_prs_slug ON ticket_prs (workspace, slug)";

/// The `ticket_pr_reads` table (step 46): when overlordd last read all of a ticket's pull requests from GitHub.
pub const TICKET_PR_READS_TABLE: &str = "CREATE TABLE ticket_pr_reads (
        workspace TEXT NOT NULL, slug TEXT NOT NULL, read_ts REAL NOT NULL,
        PRIMARY KEY (workspace, slug)
    ) WITHOUT ROWID";

/// The three free-text fields of a ticket state a model may leak call markup into, as JSON pointers.
const STATE_TEXTS: [&str; 3] = ["/waiting_on", "/summary", "/confidence/reason"];

/// `state` (a stored ticket state's JSON) with call markup cut from its free-text fields; `None` when none holds any
/// or the text is not a JSON object.
fn cut_state(state: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(state).ok()?;
    let mut changed = false;
    for pointer in STATE_TEXTS {
        let Some(slot) = value.pointer_mut(pointer) else {
            continue;
        };
        let Some(head) = slot.as_str().and_then(overlord_core::call_markup::cut) else {
            continue;
        };
        *slot = serde_json::Value::String(head.to_owned());
        changed = true;
    }
    changed.then(|| value.to_string())
}

/// Step 39: `cut_state` on every `watchers.state` and `watcher_history.state` holding a call-markup marker, the count of
/// each logged.
fn cut_call_markup(c: &Connection) -> rusqlite::Result<()> {
    let leaked = overlord_core::call_markup::MARKERS
        .iter()
        .map(|marker| format!("instr(state, '{marker}') > 0"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let (mut states, mut points) = (0_usize, 0_usize);
    let watchers: Vec<(String, String, String)> = c
        .prepare(&format!(
            "SELECT workspace, slug, state FROM watchers WHERE state IS NOT NULL AND ({leaked})"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (workspace, slug, state) in watchers {
        if let Some(cut) = cut_state(&state) {
            c.execute(
                "UPDATE watchers SET state = ?1 WHERE workspace = ?2 AND slug = ?3",
                (cut, workspace, slug),
            )?;
            states += 1;
        }
    }
    let history: Vec<(String, String, f64, String)> = c
        .prepare(&format!(
            "SELECT workspace, slug, ts, state FROM watcher_history WHERE {leaked}"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (workspace, slug, ts, state) in history {
        if let Some(cut) = cut_state(&state) {
            c.execute(
                "UPDATE watcher_history SET state = ?1 WHERE workspace = ?2 AND slug = ?3 AND ts = ?4",
                (cut, workspace, slug, ts),
            )?;
            points += 1;
        }
    }
    tracing::info!(
        "migration 39: cut call markup from {states} watcher state(s) and {points} history point(s)"
    );
    Ok(())
}

/// Step 37's repair: each closed ticket whose watcher state is none, or not already a full `merged` or `closed`, as
/// `tickets::close` stamps it, reads `merged` when its pull request merged (its `merged` merge ticket on its
/// `pr_number` with a `merged`/`merged-outside` event, in the repository its `pr_url` names), else `closed`; at full
/// progress, summed up by the note written with the close, else by the close's kind. The history keeps its points.
const FINAL_STATES: &str = "
    UPDATE watchers SET state = json_object(
        'updated_at', strftime('%Y-%m-%dT%H:%M:%SZ', c.closed_ts, 'unixepoch'),
        'current_status', CASE WHEN c.merged THEN 'merged' ELSE 'closed' END,
        'previous_status', COALESCE(json_extract(watchers.state, '$.current_status'), 'not started'),
        'summary', COALESCE(c.note, CASE WHEN c.merged THEN 'PR #' || c.pr_number || ' merged.' ELSE 'Closed.' END),
        'progress', 1.0,
        'confidence', json_object('value', 1.0, 'reason', 'Read from how the ticket closed.')),
      updated_ts = c.closed_ts
    FROM (SELECT s.workspace, s.slug, s.closed_ts, s.pr_number,
            EXISTS (SELECT 1 FROM merge_ticket q JOIN merge_event e
                      ON e.workspace=q.workspace AND e.repo=q.repo AND e.pr=q.pr
                     AND e.kind IN ('merged','merged-outside')
                    WHERE q.workspace=s.workspace AND q.slug=s.slug AND q.pr=s.pr_number AND q.state='merged'
                      AND (s.pr_url IS NULL OR instr(lower(s.pr_url), '/' || lower(q.repo) || '/pull/') > 0)) AS merged,
            (SELECT n.text FROM subject_notes n WHERE n.workspace=s.workspace AND n.slug=s.slug AND n.ts=s.closed_ts
              ORDER BY n.id DESC LIMIT 1) AS note
          FROM subjects s WHERE s.closed_ts IS NOT NULL) c
    WHERE watchers.workspace = c.workspace AND watchers.slug = c.slug
      AND (watchers.state IS NULL
           OR NOT (json_extract(watchers.state, '$.current_status') IN ('merged', 'closed')
                   AND json_extract(watchers.state, '$.progress') = 1));
";

/// Step 33's drops, rename and deletions.
const MAILBOX_GONE: &str = "
    DROP TABLE mail_deliveries;
    DROP TABLE mail_messages;
    DROP TABLE mail_aliases;
    DROP TABLE mail_sessions;
    DROP TABLE wake_events;
    DROP TABLE wake_cursors;
    ALTER TABLE quiet_wakes RENAME TO starting_tickets;
    ALTER TABLE subjects DROP COLUMN thread_id;
    ALTER TABLE subjects DROP COLUMN last_reply_id;
    ALTER TABLE subjects DROP COLUMN last_reply_ts;
    ALTER TABLE subjects DROP COLUMN reply_ack_ts;
    ALTER TABLE subjects DROP COLUMN main_ts;
    ALTER TABLE supervisor_pushes DROP COLUMN message_id;
    DELETE FROM waits WHERE kind = 'main';
    DELETE FROM settings WHERE id = 'messaging.backend';
    DELETE FROM jobs WHERE type = 'mail.send';
    DELETE FROM crons WHERE action = 'mail.send';
    DELETE FROM rule_amendments WHERE id IN ('mail', 'inbox');";

/// Step 33: the mail rule's placeholder as the peers rule's.
fn peers_start(text: &str) -> String {
    text.replace("MAIL_START", "PEERS_START")
}

/// The `artifacts` table (step 41): one row per HTML file an agent published with `overlord lavish`, owned by its
/// authoring session and ticket (`slug`, none for a main session), live while the ticket is open and archived as one
/// file when it closes. `file` is the absolute, canonical path lavish serves (after archiving, the archive's).
pub const ARTIFACTS_TABLE: &str = "CREATE TABLE artifacts (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        id TEXT NOT NULL,
        session TEXT NOT NULL,
        slug TEXT,
        file TEXT NOT NULL,
        title TEXT NOT NULL,
        lavish_key TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('open','ended','archived')),
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        ended_ts REAL,
        PRIMARY KEY (workspace, id)
    ) WITHOUT ROWID";

/// One open artifact per file of a workspace.
pub const ARTIFACTS_OPEN_FILE: &str =
    "CREATE UNIQUE INDEX artifacts_open_file ON artifacts (workspace, file) WHERE state = 'open'";

/// The `session_names` table (step 32): every session name ever picked or given, compared case-insensitively.
pub const SESSION_NAMES_TABLE: &str =
    "CREATE TABLE session_names (name TEXT PRIMARY KEY COLLATE NOCASE) WITHOUT ROWID";

/// Step 32: the names the mailbox registered and the names sessions carry, once each.
const SESSION_NAMES_SEED: &str = "INSERT OR IGNORE INTO session_names
    SELECT name FROM mail_sessions UNION SELECT name FROM sessions";

/// The `merge_ticket` table (step 29): one ticket per pull request, the session that asked for it, the head it was
/// asked on, and its state (`requested`, `granted`, `merged`, `closed`, `expired`, `withdrawn`, `revoked`).
pub const MERGE_TICKET_TABLE: &str = "CREATE TABLE merge_ticket (
        workspace TEXT NOT NULL, repo TEXT NOT NULL, pr INTEGER NOT NULL,
        base TEXT NOT NULL, slug TEXT NOT NULL, session TEXT NOT NULL,
        head_sha TEXT NOT NULL,
        state TEXT NOT NULL,
        requested_ts REAL NOT NULL, granted_ts REAL, expires_ts REAL,
        note TEXT, reviewer TEXT, phase_ts REAL, updated_ts REAL NOT NULL,
        PRIMARY KEY (workspace, repo, pr)
    )";

/// The live tickets of a workspace by state.
pub const MERGE_TICKET_STATE: &str =
    "CREATE INDEX merge_ticket_state ON merge_ticket (workspace, state)";

/// Step 29: the tickets in, the queue out. A non-`done` queue row becomes a `requested` ticket held by its ticket's
/// session; the queue's tables, its fact-log entity (`seeded` facts of table `queue`), its gate jobs and its panel
/// section's flag go. The lane switches (`merge.enabled.*`) stay: an off lane is granted no merge.
const MERGE_TICKETS: &str = "
    INSERT INTO merge_ticket (workspace, repo, pr, base, slug, session, head_sha, state, requested_ts, reviewer,
                              phase_ts, updated_ts)
      SELECT q.workspace, q.repo, q.pr, q.base, q.slug,
             COALESCE((SELECT s.session FROM subjects s WHERE s.workspace = q.workspace AND s.slug = q.slug), ''),
             q.head_sha, 'requested', q.enqueued_ts, q.reviewer, q.enqueued_ts, q.updated_ts
        FROM merge_queue q WHERE q.phase <> 'done';
    DROP TABLE merge_queue;
    DROP TABLE merge_after;
    DROP TABLE merge_plan;
    DROP TABLE queue_view_shadow;
    DELETE FROM facts WHERE kind = 'seeded' AND json_extract(body, '$.table') = 'queue';
    DELETE FROM jobs WHERE type = 'merge.gate';
    DELETE FROM settings WHERE id = 'panel.section.merge';";

/// The `scout_scans` table (step 30): one row per source a workspace scans, its last scan's start and end.
pub const SCOUT_SCANS_TABLE: &str = "CREATE TABLE scout_scans (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        source TEXT NOT NULL,
        created_ts REAL NOT NULL,
        scan_start_ts REAL,
        scan_end_ts REAL,
        PRIMARY KEY (workspace, source)
    ) WITHOUT ROWID";

/// Step 30's data: the rows seeded from the live per-source scout sessions, `scout.model` from their models (most
/// frequent, ties to the smallest source; a stored one is kept), the orphans dropped, `unsure_ts` added.
const SCOUT_SCANS_STEP: &str = "
    INSERT INTO scout_scans (workspace, source, created_ts, scan_start_ts, scan_end_ts)
      SELECT workspace, instance, created_ts, scan_start_ts, scan_end_ts FROM sessions
       WHERE profile = 'scout' AND instance IS NOT NULL AND instance <> 'all' AND retired_ts IS NULL;
    INSERT OR IGNORE INTO settings (workspace, id, value, updated_ts)
      SELECT workspace, 'scout.model', model, CAST(strftime('%s','now') AS REAL) FROM (
        SELECT workspace, model,
               ROW_NUMBER() OVER (PARTITION BY workspace ORDER BY COUNT(*) DESC, MIN(instance) ASC) AS pick
          FROM sessions
         WHERE profile = 'scout' AND instance IS NOT NULL AND instance <> 'all' AND retired_ts IS NULL
           AND model IS NOT NULL AND model <> ''
         GROUP BY workspace, model
      ) WHERE pick = 1;
    DELETE FROM settings WHERE id LIKE 'scout.%.retired-model' OR id = 'vocab.triager';
    DELETE FROM prompt_overrides WHERE id IN ('scout', 'triager');
    ALTER TABLE todo_proposals ADD COLUMN unsure_ts REAL;";

/// Step 31's SQL: `substr(x, 11)` is what follows `anthropic/` (10 characters). A model setting is `workspace.model`,
/// `reviewers.model`, `footprint.model`, `watchers.model`, `navigator.model`, `scout.model`, `orchestrator.model` or any
/// `model.*` (the per-role and per-session choices and `model.fallback`).
const MIMIC_REFS: &str = "
    UPDATE settings SET value = 'mimic/' || substr(value, 11)
      WHERE value LIKE 'anthropic/%'
        AND (id IN ('workspace.model', 'reviewers.model', 'footprint.model', 'watchers.model', 'navigator.model',
                    'scout.model', 'orchestrator.model')
             OR id LIKE 'model.%');
    UPDATE sessions SET model = 'mimic/' || substr(model, 11) WHERE model LIKE 'anthropic/%';
    UPDATE workspaces SET model = 'mimic/' || substr(model, 11) WHERE model LIKE 'anthropic/%';
    UPDATE model_overrides SET configured = 'mimic/' || substr(configured, 11) WHERE configured LIKE 'anthropic/%';
    UPDATE model_overrides SET back = 'mimic/' || substr(back, 11) WHERE back LIKE 'anthropic/%';
    UPDATE model_overrides SET model = 'mimic/' || substr(model, 11) WHERE model LIKE 'anthropic/%';
    DELETE FROM settings WHERE id IN ('models.mimic', 'models.mimic-tier', 'models.mimic-moved', 'models.mimic-down');
";

/// The `web_passkeys` table (step 28): one webauthn-rs `Passkey` per credential, as JSON, and the counter its last
/// login showed.
pub const WEB_PASSKEYS_TABLE: &str = "CREATE TABLE web_passkeys (
        id TEXT PRIMARY KEY,
        subject TEXT NOT NULL,
        passkey TEXT NOT NULL,
        sign_count INTEGER NOT NULL,
        created_ts REAL NOT NULL
    )";

/// The `web_challenges` table (step 28): one row per ceremony begun, its state as JSON (webauthn-rs's until step 108,
/// a Google sign-in's since).
pub const WEB_CHALLENGES_TABLE: &str = "CREATE TABLE web_challenges (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        state TEXT NOT NULL,
        created_ts REAL NOT NULL
    )";

/// Step 20's table.
const MODEL_OVERRIDES: &str = "CREATE TABLE model_overrides (
        workspace TEXT NOT NULL,
        agent TEXT NOT NULL,
        slug TEXT,
        configured TEXT,
        back TEXT NOT NULL,
        model TEXT NOT NULL,
        reason TEXT NOT NULL,
        set_ts REAL NOT NULL,
        PRIMARY KEY (workspace, agent)
    ) WITHOUT ROWID;";

/// Step 20's repair: an agent whose row records the very model a `[provider-fallback]` mail says it was moved to is
/// still on a past fallback, its own model surviving only in that mail's "Back to its recorded model" command. Each
/// such agent gets an override, scoped to the ticket it holds now, so the pass restores it at its next ticket
/// boundary; the mail's model matching the one it inherits means it had none of its own, and it keeps inheriting.
fn backfill_overrides(c: &Connection) -> rusqlite::Result<()> {
    let rows: Vec<(String, String, String, Option<String>)> = c
        .prepare(
            "SELECT a.workspace, a.name, a.model,
                    COALESCE(w.model, (SELECT l.model FROM agents l WHERE l.workspace = w.key AND l.name = w.lead))
             FROM agents a JOIN workspaces w ON w.key = a.workspace
             WHERE a.model IS NOT NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (workspace, agent, model, inherited) in rows {
        let sent: Option<(String, String)> = c
            .query_row(
                "SELECT body, created_ts FROM mail_messages
                 WHERE workspace=? AND subject=? ORDER BY id DESC LIMIT 1",
                rusqlite::params![
                    workspace,
                    format!("[provider-fallback] {agent} moved to {model}")
                ],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((body, at)) = sent else { continue };
        let Some(back) = moved_from(&body) else {
            continue;
        };
        let slug: Option<String> = c
            .query_row(
                "SELECT slug FROM subjects WHERE workspace=? AND agent=? AND closed_ts IS NULL
                 ORDER BY created_ts, slug LIMIT 1",
                rusqlite::params![workspace, agent],
                |r| r.get(0),
            )
            .optional()?;
        let configured = if inherited.as_deref() == Some(back.as_str()) {
            None
        } else {
            Some(back.clone())
        };
        c.execute(
            "INSERT OR IGNORE INTO model_overrides (workspace, agent, slug, configured, back, model, reason, set_ts)
             VALUES (?,?,?,?,?,?,?,CAST(strftime('%s', ?) AS REAL))",
            rusqlite::params![
                workspace,
                agent,
                slug,
                configured,
                back,
                model,
                "an earlier fallback rewrote its recorded model",
                at
            ],
        )?;
    }
    Ok(())
}

/// The model a fallback mail says the agent moved from: the last `--model` of its "Back to its recorded model" command,
/// unquoted. None when the body carries no such line.
fn moved_from(body: &str) -> Option<String> {
    let line = body
        .lines()
        .find(|l| l.contains("Back to its recorded model"))?;
    let model = line.rsplit(" --model ").next()?;
    let model = model.trim().trim_end_matches('`').trim();
    Some(
        model
            .strip_prefix('\'')
            .and_then(|m| m.strip_suffix('\''))
            .unwrap_or(model)
            .to_owned(),
    )
    .filter(|m| !m.is_empty())
}
const PROPOSAL_SENT: &str = "ALTER TABLE todo_proposals ADD COLUMN msg_ts REAL;
    UPDATE todo_proposals SET msg_ts = (SELECT MIN(f.msg_ts) FROM todo_followups f
                                         WHERE f.workspace = todo_proposals.workspace AND f.todo_id = todo_proposals.id);
    UPDATE todos SET cited_ts = COALESCE(
        (SELECT MIN(s.msg_ts) FROM todo_sources s WHERE s.workspace = todos.workspace AND s.todo_id = todos.id),
        (SELECT MIN(f.msg_ts) FROM todo_followups f WHERE f.workspace = todos.workspace AND f.todo_id = todos.id))
     WHERE cited_ts IS NULL;";

/// The `todos` CHECK's state list before and after step 12.
const STATES_BEFORE: &str = "'error','cancelled')";
const STATES_AFTER: &str = "'error','cancelled','noise')";

/// Step 16's table.
const CLIENT_TOKENS: &str = "CREATE TABLE client_tokens (hash TEXT NOT NULL PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('agent','loup')), workspace TEXT, agent TEXT, name TEXT, created_ts REAL NOT NULL, last_used_ts REAL, revoked_ts REAL) WITHOUT ROWID;";

/// Step 86's `client_tokens`: a user's token is of kind `user` or, minted for one release more, `loup`.
const CLIENT_TOKENS_USER: &str = "(
        hash TEXT NOT NULL PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('session','user','loup')),
        workspace TEXT,
        session TEXT,
        name TEXT,
        created_ts REAL NOT NULL,
        last_used_ts REAL,
        revoked_ts REAL
    ) WITHOUT ROWID";

/// Step 91's `waits`: a fact is a pull request merged or live, a sha live, the main session's answer, or a node back.
const WAITS_NODE: &str = "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('merged','live','main','node')),
        target TEXT NOT NULL DEFAULT '',
        declared_ts REAL NOT NULL,
        checked_ts REAL,
        held_ts REAL,
        evidence TEXT,
        released_ts REAL,
        woken_ts REAL,
        PRIMARY KEY (workspace, slug, kind, target)
    )";

/// Step 14's table, and the commitment flag.
const FOLLOWUPS: &str = "CREATE TABLE todo_followups (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        todo_id TEXT NOT NULL,
        channel TEXT NOT NULL,
        msg_id TEXT NOT NULL,
        permalink TEXT,
        sender TEXT,
        msg_ts REAL,
        chat TEXT,
        kind TEXT NOT NULL CHECK (kind IN ('decision','calendar','commitment')),
        op TEXT CHECK (op IN ('create','update','delete')),
        spec TEXT NOT NULL,
        state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open','looking','ready','sending','done','failed','dismissed')),
        answer TEXT CHECK (answer IN ('yes','no')),
        draft TEXT,
        comment TEXT,
        event_id TEXT,
        current TEXT,
        scout TEXT,
        token TEXT,
        dispatched_ts REAL,
        result TEXT,
        error TEXT,
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        CHECK ((kind = 'calendar') = (op IS NOT NULL))
    );
    CREATE INDEX todo_followups_todo ON todo_followups(workspace, todo_id);
    ALTER TABLE todos ADD COLUMN commitment INTEGER NOT NULL DEFAULT 0 CHECK (commitment IN (0,1));";

/// Edit `todos`' stored SQL in place, replacing `before` by `after` (see [`allow_noise`]); exactly one row must change,
/// `step` names the migration in the refusal.
fn edit_todos_sql(c: &Connection, before: &str, after: &str, step: u32) -> rusqlite::Result<()> {
    edit_table_sql(c, "todos", before, after, step)
}

/// Edit `table`'s stored SQL in place, replacing `before` by `after` (see [`allow_noise`]); exactly one row must
/// change, `step` names the migration in the refusal.
fn edit_table_sql(
    c: &Connection,
    table: &str,
    before: &str,
    after: &str,
    step: u32,
) -> rusqlite::Result<()> {
    let version: i64 = c.pragma_query_value(None, "schema_version", |r| r.get(0))?;
    c.pragma_update(None, "writable_schema", true)?;
    let changed = c.execute(
        "UPDATE sqlite_schema SET sql = replace(sql, ?1, ?2)
          WHERE type = 'table' AND name = ?3 AND instr(sql, ?1) > 0",
        [before, after, table],
    );
    let bumped = c.pragma_update(None, "schema_version", version + 1);
    let restored = c.pragma_update(None, "writable_schema", false);
    let changed = changed?;
    bumped?;
    restored?;
    if changed == 1 {
        return Ok(());
    }
    Err(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
        Some(format!(
            "migration {step}: {table}'s CHECK not found ({changed} rows held {before})"
        )),
    ))
}

/// Step 15: `todos.commitment` admits `2` (made by the user), `todos.due_ts` holds a commitment's deadline, and
/// `todo_followups.kind` admits `done` (telling the person a commitment is done). Every existing row satisfies both
/// wider CHECKs, so they are edited in place, as step 12's.
fn own_commitments(c: &Connection) -> rusqlite::Result<()> {
    edit_todos_sql(
        c,
        "CHECK (commitment IN (0,1))",
        "CHECK (commitment IN (0,1,2))",
        15,
    )?;
    edit_table_sql(
        c,
        "todo_followups",
        "CHECK (kind IN ('decision','calendar','commitment'))",
        "CHECK (kind IN ('decision','calendar','commitment','done'))",
        15,
    )?;
    c.execute_batch("ALTER TABLE todos ADD COLUMN due_ts REAL;")
}

/// Step 12: `todos.state`'s CHECK admits `noise`. A rebuild would renumber the rowids `todos_fts` is keyed by and drop
/// its triggers, so the table's stored SQL is edited in place: SQLite documents this for a CHECK every existing row still
/// satisfies (<https://sqlite.org/lang_altertable.html#otheralter>), bumping `schema_version` so every connection rereads
/// it. Exactly one row must change: a schema that no longer reads as step 1 wrote it is refused, not half-migrated.
fn allow_noise(c: &Connection) -> rusqlite::Result<()> {
    edit_todos_sql(c, STATES_BEFORE, STATES_AFTER, 12)
}

/// Step 13: `investigating` becomes `in_progress`. The CHECK first admits both, so the rows can move, then only the new
/// name; the journal's lines follow, and a stored word for the state or its menu entry moves to the new term's id
/// (one already there wins).
fn rename_in_progress(c: &Connection) -> rusqlite::Result<()> {
    edit_todos_sql(c, "'investigating',", "'investigating','in_progress',", 13)?;
    c.execute_batch(
        "UPDATE todos SET state = 'in_progress' WHERE state = 'investigating';
         UPDATE todo_events SET state = 'in_progress' WHERE state = 'investigating';
         UPDATE OR IGNORE settings SET id = 'vocab.state.todo.in_progress' WHERE id = 'vocab.state.todo.investigating';
         UPDATE OR IGNORE settings SET id = 'vocab.menu.todo.in_progress' WHERE id = 'vocab.menu.todo.investigating';
         DELETE FROM settings WHERE id IN ('vocab.state.todo.investigating', 'vocab.menu.todo.investigating');",
    )?;
    edit_todos_sql(c, "'investigating','in_progress',", "'in_progress',", 13)
}

/// Step 9: `todos.channel` and `todos.cited_ts`, each row's from its citations or its source.
fn backfill_provenance(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "ALTER TABLE todos ADD COLUMN channel TEXT;
         ALTER TABLE todos ADD COLUMN cited_ts REAL;",
    )?;
    let todos: Vec<(String, String, String)> = c
        .prepare("SELECT workspace, id, source FROM todos")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut cited = c.prepare(
        "SELECT channel, msg_id, msg_ts FROM todo_sources WHERE workspace=? AND todo_id=? ORDER BY rowid",
    )?;
    let mut write =
        c.prepare("UPDATE todos SET channel=?, cited_ts=? WHERE workspace=? AND id=?")?;
    for (workspace, id, source) in todos {
        let rows: Vec<(String, String, Option<f64>)> = cited
            .query_map([&workspace, &id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let (channel, sent) = crate::citation::provenance(
            &source,
            rows.iter()
                .map(|(ch, msg, ts)| (ch.as_str(), msg.as_str(), *ts)),
        );
        write.execute(rusqlite::params![channel, sent, workspace, id])?;
    }
    Ok(())
}

/// Step 4: every row naming `spare-cycles/overlord` names `Les-Sherpas/overlord`, so its lane, queue rows (their
/// places kept), reviews, waits and settings follow the repository: the queue's tables, `waits.target`,
/// `subjects.pr_url`, the queue entity's facts (their `queue:<repo>#<pr>` key and `"repo"` in their body) and shadow,
/// and every settings id spelling the repo. A row already under the new name wins over the one renamed into it, which
/// stays under the old name (or, for a setting, goes). Each statement matches only the old name, so a second run
/// changes nothing.
const MOVE_OVERLORD: &str = "
    UPDATE OR IGNORE merge_queue SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE merge_reviews SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE review_requests SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE OR IGNORE merge_plan SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE merge_event SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE OR IGNORE merge_after SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE OR IGNORE merge_after SET dep_repo = 'Les-Sherpas/overlord' WHERE lower(dep_repo) = 'spare-cycles/overlord';
    UPDATE OR IGNORE lane_facts SET repo = 'Les-Sherpas/overlord' WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE OR IGNORE queue_view_shadow
       SET repo = 'Les-Sherpas/overlord',
           columns = replace(columns, '\"spare-cycles/overlord\"', '\"Les-Sherpas/overlord\"')
     WHERE lower(repo) = 'spare-cycles/overlord';
    UPDATE OR IGNORE facts
       SET key = replace(key, 'queue:spare-cycles/overlord#', 'queue:Les-Sherpas/overlord#'),
           body = replace(body, '\"spare-cycles/overlord\"', '\"Les-Sherpas/overlord\"')
     WHERE instr(key, 'queue:spare-cycles/overlord#') > 0 OR instr(body, '\"spare-cycles/overlord\"') > 0;
    UPDATE OR IGNORE waits SET target = replace(target, 'spare-cycles/overlord', 'Les-Sherpas/overlord')
     WHERE instr(target, 'spare-cycles/overlord') > 0;
    UPDATE subjects SET pr_url = replace(pr_url, 'github.com/spare-cycles/overlord/', 'github.com/Les-Sherpas/overlord/')
     WHERE instr(pr_url, 'github.com/spare-cycles/overlord/') > 0;
    UPDATE OR IGNORE settings SET id = replace(id, 'spare-cycles/overlord', 'Les-Sherpas/overlord')
     WHERE instr(id, 'spare-cycles/overlord') > 0;
    DELETE FROM settings WHERE instr(id, 'spare-cycles/overlord') > 0;
";

/// Step 25: step 4 undone. Overlord's home is `spare-cycles/overlord` again and `Les-Sherpas/overlord` a fork, so every
/// row step 4 moved (and every row written under the work name since) names `spare-cycles/overlord`, by the same
/// statements with the names swapped: queue places kept, a row already under the home name wins. The work lane's
/// account override goes first: the home lane merges as the perso account its registry row names, never the work
/// account that override held. A second run changes nothing.
const MOVE_OVERLORD_HOME: &str = "
    DELETE FROM settings WHERE lower(id) = 'merge.repo.les-sherpas/overlord.account';
    UPDATE OR IGNORE merge_queue SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE merge_reviews SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE review_requests SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE OR IGNORE merge_plan SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE merge_event SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE OR IGNORE merge_after SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE OR IGNORE merge_after SET dep_repo = 'spare-cycles/overlord' WHERE lower(dep_repo) = 'les-sherpas/overlord';
    UPDATE OR IGNORE lane_facts SET repo = 'spare-cycles/overlord' WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE OR IGNORE queue_view_shadow
       SET repo = 'spare-cycles/overlord',
           columns = replace(columns, '\"Les-Sherpas/overlord\"', '\"spare-cycles/overlord\"')
     WHERE lower(repo) = 'les-sherpas/overlord';
    UPDATE OR IGNORE facts
       SET key = replace(key, 'queue:Les-Sherpas/overlord#', 'queue:spare-cycles/overlord#'),
           body = replace(body, '\"Les-Sherpas/overlord\"', '\"spare-cycles/overlord\"')
     WHERE instr(key, 'queue:Les-Sherpas/overlord#') > 0 OR instr(body, '\"Les-Sherpas/overlord\"') > 0;
    UPDATE OR IGNORE waits SET target = replace(target, 'Les-Sherpas/overlord', 'spare-cycles/overlord')
     WHERE instr(target, 'Les-Sherpas/overlord') > 0;
    UPDATE subjects SET pr_url = replace(pr_url, 'github.com/Les-Sherpas/overlord/', 'github.com/spare-cycles/overlord/')
     WHERE instr(pr_url, 'github.com/Les-Sherpas/overlord/') > 0;
    UPDATE OR IGNORE settings SET id = replace(id, 'Les-Sherpas/overlord', 'spare-cycles/overlord')
     WHERE instr(id, 'Les-Sherpas/overlord') > 0;
    DELETE FROM settings WHERE instr(id, 'Les-Sherpas/overlord') > 0;
";

/// The `sessions` table (step 24): every child process overlord runs, whatever it is for. `profile` names the prompt it
/// runs after the common one (none: a bare session); `main` marks the main session, at most one per workspace
/// (`SESSIONS_MAIN`) and always a `soul`; `instance` is what a standing profile is one of (a scout's source, a
/// reviewer's slot), and a live standing session is the only one of its instance (`SESSIONS_INSTANCE`).
pub(crate) const SESSIONS_TABLE: &str = "CREATE TABLE sessions (
    workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
    name TEXT NOT NULL,
    profile TEXT CHECK (profile IS NULL OR profile IN ('soul','worker','scout','triager','reviewer')),
    main INTEGER NOT NULL DEFAULT 0 CHECK (main IN (0,1)),
    instance TEXT,            -- the scout's source, the reviewer's slot; NULL otherwise
    pane TEXT,                -- the home (the session host's label/home id)
    home TEXT,                -- the directory it runs in
    brief TEXT,               -- the filled profile prompt file
    model TEXT,
    omp_session TEXT,         -- the session file
    created_ts REAL NOT NULL,
    joined_ts REAL,
    last_activity_ts REAL,
    retired_ts REAL,
    gone_ts REAL,
    idle_ts REAL NOT NULL DEFAULT 0,   -- reviewers' last idle
    scan_start_ts REAL,                -- scouts
    scan_end_ts REAL,                  -- scouts
    PRIMARY KEY (workspace, name),
    CHECK (main = 0 OR profile = 'soul')
)";

/// At most one main session per workspace (step 24).
pub const SESSIONS_MAIN: &str =
    "CREATE UNIQUE INDEX sessions_main ON sessions(workspace) WHERE main = 1";

/// One live standing session per instance of its profile (step 24): a scout per source, one triager, a reviewer per
/// slot.
pub const SESSIONS_INSTANCE: &str =
    "CREATE UNIQUE INDEX sessions_instance ON sessions(workspace, profile, COALESCE(instance, ''))
    WHERE retired_ts IS NULL AND profile IN ('scout','triager','reviewer')";

/// The profiles overlord keeps at most one live session of per workspace (step 97), `sessions_instance` widened over
/// step 24's three: the orchestrator and the sweeper run one per workspace (`overlord::orchestrator::keep`), and a
/// second live row of either is what let two children host one workspace's orchestrator at once. Step 24's own list
/// stands: it is the index a shipped release installs.
const SINGLETON_PROFILES: &str = "('scout','triager','reviewer','orchestrator','sweeper')";

/// Step 24's rows: the lead, then the standing roles (scouts, triagers, reviewers), then the agents, the order the
/// lookup of a name by role followed, so a name two of them held keeps the row that lookup found. A scout's own
/// `agents` row carries its timestamps only; the lead's, its model and timestamps (its brief is written at its next
/// start).
const SESSIONS_ROWS: &str = "
    INSERT OR IGNORE INTO sessions (workspace, name, profile, main, pane, home, omp_session, model, brief,
                                    created_ts, joined_ts, last_activity_ts)
      SELECT w.key, w.lead, 'soul', 1, w.lead_pane, w.home, w.lead_session, a.model, NULL,
             w.created_ts, a.joined_ts, a.last_activity_ts
        FROM workspaces w LEFT JOIN agents a ON a.workspace = w.key AND a.name = w.lead;
    INSERT OR IGNORE INTO sessions (workspace, name, profile, main, instance, pane, home, brief, model, omp_session,
                                    created_ts, scan_start_ts, scan_end_ts)
      SELECT workspace, agent, 'scout', 0, source, pane, home, brief, model, session,
             created_ts, scan_start_ts, scan_end_ts
        FROM scouts ORDER BY workspace, source;
    UPDATE sessions SET
        joined_ts = (SELECT a.joined_ts FROM agents a WHERE a.workspace = sessions.workspace AND a.name = sessions.name),
        last_activity_ts = (SELECT a.last_activity_ts FROM agents a
                             WHERE a.workspace = sessions.workspace AND a.name = sessions.name),
        gone_ts = (SELECT a.gone_ts FROM agents a WHERE a.workspace = sessions.workspace AND a.name = sessions.name)
      WHERE profile = 'scout';
    INSERT OR IGNORE INTO sessions (workspace, name, profile, main, pane, home, brief, model, omp_session, created_ts)
      SELECT workspace, agent, 'triager', 0, pane, home, brief, model, session, created_ts
        FROM triagers ORDER BY workspace;
    INSERT OR IGNORE INTO sessions (workspace, name, profile, main, instance, pane, home, brief, model, omp_session,
                                    created_ts, idle_ts)
      SELECT workspace, agent, 'reviewer', 0, slot, pane, home, brief, model, session, created_ts, idle_ts
        FROM reviewers ORDER BY workspace, slot;
    INSERT OR IGNORE INTO sessions (workspace, name, profile, main, pane, home, brief, model, omp_session,
                                    created_ts, joined_ts, last_activity_ts, retired_ts, gone_ts)
      SELECT workspace, name, 'worker', 0, pane, home, brief, model, session,
             created_ts, joined_ts, last_activity_ts, retired_ts, gone_ts
        FROM agents a
       WHERE NOT EXISTS (SELECT 1 FROM scouts s WHERE s.workspace = a.workspace AND s.agent = a.name);";

/// Step 24's rebuilt tables: each one's name, its new columns, and the old columns' values in that order. Every
/// other column, constraint and table option is kept.
const SESSIONS_REBUILDS: &[(&str, &str, &str)] = &[
    (
        "workspaces",
        "(
        key TEXT PRIMARY KEY,
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        model TEXT,
        cwd TEXT,
        name TEXT,
        brief_version INTEGER NOT NULL DEFAULT 1,
        stopped_ts REAL
    )",
        "key, created_ts, updated_ts, model, cwd, name, brief_version, stopped_ts",
    ),
    (
        "subjects",
        "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slug TEXT NOT NULL,
        id TEXT,
        old_id TEXT,
        title TEXT NOT NULL DEFAULT '',
        body TEXT NOT NULL DEFAULT '',
        session TEXT,
        thread_id TEXT,
        repo TEXT,
        worktree TEXT,
        branch TEXT,
        level TEXT NOT NULL DEFAULT 'NONE' CHECK (level IN ('CRITICAL','HIGH','MEDIUM','LOW','NONE')),
        opened_by TEXT,
        created_ts REAL NOT NULL,
        closed_ts REAL,
        pr_number INTEGER,
        pr_url TEXT,
        last_reply_id INTEGER,
        last_reply_ts REAL,
        reply_ack_ts REAL,
        main_ts REAL,
        pending_brief TEXT,
        PRIMARY KEY (workspace, slug),
        FOREIGN KEY (workspace, session) REFERENCES sessions(workspace, name)
    )",
        "workspace, slug, id, old_id, title, body, agent, thread_id, repo, worktree, branch, level, opened_by, \
         created_ts, closed_ts, pr_number, pr_url, last_reply_id, last_reply_ts, reply_ack_ts, lead_ts, pending_brief",
    ),
    (
        "asks",
        "(
        id INTEGER PRIMARY KEY,
        session TEXT NOT NULL,
        pid INTEGER NOT NULL,
        request TEXT NOT NULL,
        html TEXT NOT NULL,
        created_ts REAL NOT NULL,
        state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','answered','cancelled','gone')),
        answered_ts REAL,
        answer TEXT,
        kind TEXT NOT NULL DEFAULT 'form' CHECK (kind IN ('form','tool'))
    )",
        "id, agent, pid, request, html, created_ts, state, answered_ts, answer, kind",
    ),
    (
        "brief_notices",
        "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        session TEXT NOT NULL,
        brief TEXT NOT NULL,
        profile TEXT,
        read_rules TEXT,
        changed TEXT NOT NULL,
        version INTEGER NOT NULL,
        changed_ts REAL NOT NULL,
        PRIMARY KEY (workspace, session)
    )",
        "workspace, agent, brief, CASE role WHEN 'lead' THEN 'soul' WHEN 'agent' THEN 'worker' ELSE role END, \
         read_rules, changed, version, changed_ts",
    ),
    (
        "supervisor_incidents",
        "(
        workspace TEXT NOT NULL,
        session TEXT NOT NULL,
        profile TEXT NOT NULL,
        model TEXT,
        error TEXT NOT NULL,
        retries INTEGER NOT NULL DEFAULT 0,
        since_ts REAL NOT NULL,
        notified_ts REAL,
        cleared_ts REAL,
        PRIMARY KEY (workspace, session)
    )",
        "workspace, agent, CASE role WHEN 'lead' THEN 'soul' WHEN 'agent' THEN 'worker' ELSE role END, model, error, \
         retries, since_ts, notified_ts, cleared_ts",
    ),
    (
        "idle_watches",
        "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        session TEXT NOT NULL,
        slug TEXT NOT NULL,
        nudged_ts REAL,
        PRIMARY KEY (workspace, session, slug)
    )",
        "workspace, agent, slug, nudged_ts",
    ),
    (
        "strikes",
        "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        session TEXT NOT NULL,
        subject TEXT,
        ts REAL NOT NULL,
        rule TEXT NOT NULL,
        command TEXT NOT NULL,
        voided_ts REAL,
        voided_by TEXT,
        void_reason TEXT
    )",
        "id, workspace, agent, subject, ts, CASE rule WHEN 'agent-host-reach' THEN 'session-host-reach' \
         WHEN 'overlord-lead-verb' THEN 'overlord-main-verb' ELSE rule END, command, voided_ts, voided_by, void_reason",
    ),
    (
        "strike_candidates",
        "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        session TEXT NOT NULL,
        subject TEXT,
        call TEXT NOT NULL,
        ts REAL NOT NULL,
        rule TEXT NOT NULL,
        command TEXT NOT NULL,
        told_ts REAL,
        strike INTEGER REFERENCES strikes(id),
        UNIQUE (workspace, session, call, rule)
    )",
        "id, workspace, agent, subject, call, ts, CASE rule WHEN 'agent-host-reach' THEN 'session-host-reach' \
         WHEN 'overlord-lead-verb' THEN 'overlord-main-verb' ELSE rule END, command, told_ts, strike",
    ),
    (
        "subject_notes",
        "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        text TEXT NOT NULL,
        ts REAL NOT NULL
    )",
        "id, workspace, slug, agent, text, ts",
    ),
    (
        "supervisor_pushes",
        "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        kind TEXT NOT NULL CHECK (kind IN ('nudge','escalate','stuck','ship','blocked')),
        slug TEXT,
        session TEXT,
        mark TEXT NOT NULL,
        text TEXT NOT NULL,
        message_id INTEGER,
        ts REAL NOT NULL
    )",
        "id, workspace, kind, slug, agent, mark, text, message_id, ts",
    ),
    (
        "wake_events",
        "(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        session TEXT NOT NULL,
        message_id INTEGER NOT NULL,
        subject TEXT,
        sender TEXT,
        quiet INTEGER NOT NULL DEFAULT 0
    )",
        "id, project, agent, message_id, subject, sender, quiet",
    ),
    (
        "quiet_wakes",
        "(
        project TEXT NOT NULL,
        session TEXT NOT NULL,
        slug TEXT NOT NULL,
        ts REAL NOT NULL,
        PRIMARY KEY (project, session, slug)
    )",
        "project, agent, slug, ts",
    ),
    (
        "model_overrides",
        "(
        workspace TEXT NOT NULL,
        session TEXT NOT NULL,
        slug TEXT,
        configured TEXT,
        back TEXT NOT NULL,
        model TEXT NOT NULL,
        reason TEXT NOT NULL,
        set_ts REAL NOT NULL,
        PRIMARY KEY (workspace, session)
    ) WITHOUT ROWID",
        "workspace, agent, slug, configured, back, model, reason, set_ts",
    ),
    (
        "waits",
        "(
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key),
        slug TEXT NOT NULL,
        session TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('merged','live','main')),
        target TEXT NOT NULL DEFAULT '',
        declared_ts REAL NOT NULL,
        checked_ts REAL,
        held_ts REAL,
        evidence TEXT,
        released_ts REAL,
        woken_ts REAL,
        PRIMARY KEY (workspace, slug, kind, target)
    )",
        "workspace, slug, agent, CASE kind WHEN 'lead' THEN 'main' ELSE kind END, target, declared_ts, checked_ts, \
         held_ts, evidence, released_ts, woken_ts",
    ),
    (
        "todo_events",
        "(
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL,
        todo_id TEXT NOT NULL,
        ts REAL NOT NULL,
        state TEXT NOT NULL,
        postponed_until REAL,
        note TEXT NOT NULL DEFAULT '',
        source TEXT NOT NULL DEFAULT 'main' CHECK (source IN ('main','sync')),
        level TEXT NOT NULL DEFAULT 'NONE' CHECK (level IN ('CRITICAL','HIGH','MEDIUM','LOW','NONE')),
        FOREIGN KEY (workspace, todo_id) REFERENCES todos(workspace, id)
    )",
        "id, workspace, todo_id, ts, state, postponed_until, note, \
         CASE source WHEN 'lead' THEN 'main' ELSE source END, level",
    ),
    (
        "client_tokens",
        "(
        hash TEXT NOT NULL PRIMARY KEY,
        kind TEXT NOT NULL CHECK (kind IN ('session','loup')),
        workspace TEXT,
        session TEXT,
        name TEXT,
        created_ts REAL NOT NULL,
        last_used_ts REAL,
        revoked_ts REAL
    ) WITHOUT ROWID",
        "hash, CASE kind WHEN 'agent' THEN 'session' ELSE kind END, workspace, agent, name, created_ts, last_used_ts, \
         revoked_ts",
    ),
    (
        "mail_deliveries",
        "(
        workspace TEXT NOT NULL,
        session TEXT NOT NULL,
        message_id INTEGER NOT NULL REFERENCES mail_messages(id),
        kind TEXT NOT NULL CHECK (kind IN ('to', 'cc')),
        read_ts TEXT,
        ack_ts TEXT,
        PRIMARY KEY (workspace, session, message_id)
    ) WITHOUT ROWID",
        "workspace, agent, message_id, kind, read_ts, ack_ts",
    ),
];

/// The indexes step 24's rebuilds dropped with their tables, under the same names; the strikes' is by session now.
const SESSIONS_INDEXES: &str = "
    CREATE UNIQUE INDEX workspaces_by_name ON workspaces(name) WHERE name IS NOT NULL;
    CREATE UNIQUE INDEX subjects_by_id ON subjects(workspace, id);
    CREATE INDEX asks_pending ON asks(session) WHERE state = 'pending';
    CREATE INDEX strikes_by_session ON strikes(workspace, session, subject);
    CREATE INDEX subject_notes_by_subject ON subject_notes(workspace, slug, ts);
    CREATE INDEX supervisor_pushes_by_kind ON supervisor_pushes(workspace, kind, ts);
    CREATE INDEX todo_events_by_todo ON todo_events(workspace, todo_id, ts);";

/// Step 24's last renames: the mail identities, the role tables and the lead's digest go, and the stored words, guard
/// rules and prompt overrides that named a lead or an agent name the main session or a session.
const SESSIONS_RENAMES: &str = "
    CREATE TABLE mail_sessions (
        workspace TEXT NOT NULL,
        name TEXT NOT NULL,
        program TEXT NOT NULL,
        model TEXT NOT NULL,
        task TEXT NOT NULL,
        created_ts TEXT NOT NULL,
        retired_ts TEXT,
        PRIMARY KEY (workspace, name)
    );
    INSERT INTO mail_sessions (workspace, name, program, model, task, created_ts, retired_ts)
      SELECT workspace, name, program, model, CASE task WHEN 'Swarm lead' THEN 'Main session' ELSE task END,
             created_ts, retired_ts
        FROM mail_agents;
    DROP TABLE mail_agents;
    DROP TABLE agents;
    DROP TABLE scouts;
    DROP TABLE triagers;
    DROP TABLE reviewers;
    DROP TABLE lead_digest;
    DROP INDEX IF EXISTS lead_digest_open;
    UPDATE OR IGNORE settings SET id = 'vocab.main-session' WHERE id = 'vocab.lead';
    UPDATE OR IGNORE settings SET id = 'vocab.session' WHERE id = 'vocab.agent';
    DELETE FROM settings WHERE id IN ('vocab.lead', 'vocab.agent');
    UPDATE prompt_overrides SET id = 'worker' WHERE id = 'brief';
    UPDATE prompt_overrides SET id = 'scout' WHERE id = 'scout-brief';
    UPDATE prompt_overrides SET id = 'triager' WHERE id = 'triager-brief';
    UPDATE prompt_overrides SET id = 'reviewer' WHERE id = 'reviewer-brief';
    UPDATE rule_amendments SET id = 'main-pane' WHERE id = 'lead-pane';";

/// Step 24: one `sessions` table holds every child process (`SESSIONS_ROWS`), every table naming one by its role names it a
/// session (`SESSIONS_REBUILDS`, `SESSIONS_INDEXES`), and the role tables go (`SESSIONS_RENAMES`). Placeholders in
/// the stored prompt and rule texts follow (`rename_placeholders`).
fn sessions_step(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(&format!(
        "{SESSIONS_TABLE};\n{SESSIONS_MAIN};\n{SESSIONS_INSTANCE};\n{SESSIONS_ROWS}"
    ))?;
    for (table, columns, select) in SESSIONS_REBUILDS {
        rebuild(c, table, columns, select)?;
    }
    c.execute_batch(SESSIONS_INDEXES)?;
    c.execute_batch(SESSIONS_RENAMES)?;
    rewrite_texts(
        c,
        "SELECT id, text FROM prompt_overrides",
        "UPDATE prompt_overrides SET text=? WHERE id=?",
        rename_placeholders,
    )?;
    rewrite_texts(
        c,
        "SELECT rowid, text FROM rule_amendments",
        "UPDATE rule_amendments SET text=? WHERE rowid=?",
        rename_placeholders,
    )
}

/// Rebuild `table` with `columns`: its rows, read by `select` over the old table, kept in a temporary table while the
/// old one is dropped and the new one created under its own name. No `RENAME TO`, which re-reads the whole schema for
/// each table (SQLite's 12-step procedure renames, at about 3 ms a table on a fresh db; every test process builds one).
/// The name is quoted as a `RENAME TO` stores it, so the schema text is the one a renamed table had. An `AUTOINCREMENT`
/// table keeps its sequence, so an id it handed out is never handed out again.
fn rebuild(c: &Connection, table: &str, columns: &str, select: &str) -> rusqlite::Result<()> {
    // `sqlite_sequence` exists: step 1 made `AUTOINCREMENT` tables (`wake_events`, `cron_changes`).
    let seq: Option<i64> = c
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name = ?",
            [table],
            |r| r.get(0),
        )
        .optional()?;
    c.execute_batch(&format!(
        "CREATE TEMP TABLE kept_{table} AS SELECT {select} FROM {table};
         DROP TABLE {table};
         CREATE TABLE \"{table}\" {columns};
         INSERT INTO {table} SELECT * FROM temp.kept_{table};
         DROP TABLE temp.kept_{table};"
    ))?;
    if let Some(seq) = seq {
        c.execute("DELETE FROM sqlite_sequence WHERE name = ?", [table])?;
        c.execute(
            "INSERT INTO sqlite_sequence (name, seq) VALUES (?, ?)",
            rusqlite::params![table, seq],
        )?;
    }
    Ok(())
}

/// The ids of the prompts step 80 reads as TOML: every prompt of a session's stack but the Lead Personality, which is
/// prose.
const RULED_PROMPTS: [&str; 8] = [
    "common",
    "merge",
    "lead-system",
    "worker",
    "documentalist",
    "reviewer",
    "orchestrator",
    "sweeper",
];

/// Step 80: each override of a [`RULED_PROMPTS`] prompt rewritten as the TOML document [`override_as_toml`] makes of it.
fn ruled_overrides_as_toml(c: &Connection) -> rusqlite::Result<()> {
    let rows: Vec<(String, String)> = c
        .prepare("SELECT id, text FROM prompt_overrides")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut write = c.prepare("UPDATE prompt_overrides SET text=? WHERE id=?")?;
    for (id, text) in rows {
        if !RULED_PROMPTS.contains(&id.as_str()) {
            continue;
        }
        write.execute(rusqlite::params![override_as_toml(&id, &text)?, id])?;
    }
    Ok(())
}

/// One block of an override written before step 80: its text outside rules, or a `<rule id="…">` … `</rule>` block (the
/// tag lines `swarm::rules::rule_spans` read, which refused an unclosed, nested or repeated one at every save).
enum OldBlock<'a> {
    Text(Vec<&'a str>),
    Rule { id: &'a str, body: Vec<&'a str> },
}

fn old_blocks(text: &str) -> Vec<OldBlock<'_>> {
    let mut blocks = Vec::new();
    let mut loose: Vec<&str> = Vec::new();
    let mut open: Option<(&str, Vec<&str>)> = None;
    for line in text.split('\n') {
        let tag = line.trim();
        if let Some((id, mut body)) = open.take() {
            if tag == "</rule>" {
                blocks.push(OldBlock::Rule { id, body });
            } else {
                body.push(line);
                open = Some((id, body));
            }
            continue;
        }
        match tag
            .strip_prefix("<rule id=\"")
            .and_then(|r| r.strip_suffix("\">"))
        {
            Some(id) => {
                blocks.push(OldBlock::Text(std::mem::take(&mut loose)));
                open = Some((id, Vec::new()));
            }
            None => loose.push(line),
        }
    }
    if let Some((id, body)) = open {
        blocks.push(OldBlock::Rule { id, body });
    }
    blocks.push(OldBlock::Text(loose));
    blocks
}

/// The line an old template wrapped a rule read only while the user is unnamed in, and the one closing it.
const OLD_WHEN_OPEN: &str = "{% if not user_named %}";
const OLD_WHEN_CLOSE: &str = "{% endif %}";

/// `lines` without the blank ones at either end, joined.
fn trimmed(lines: &[&str]) -> String {
    let blank = |l: &&str| l.trim().is_empty();
    let start = lines.iter().position(|l| !blank(l)).unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !blank(l))
        .map_or(start, |i| i + 1);
    lines.get(start..end).unwrap_or_default().join("\n")
}

/// An override written before step 80 as the TOML prompt `overlord::swarm::prompt_doc` reads, saying what it said:
/// - a text with no rule is the `[header]`;
/// - each `<rule id>` block is a `[[rule]]`, in order; the text before the first is the header, after the last the
///   footer, and text between two rules joins the end of the rule before it (it stays read, in place);
/// - a rule wrapped in `{% if not user_named %}` … `{% endif %}` (the Lead System's `user-name`) gets
///   `when = "user_unnamed"`;
/// - the worker's closing `start` rule is its footer, as the shipped worker prompt's is.
fn override_as_toml(id: &str, text: &str) -> rusqlite::Result<String> {
    let blocks = old_blocks(text);
    let mut header: Vec<&str> = Vec::new();
    let mut footer: Vec<&str> = Vec::new();
    // Each rule: id, text lines, read only while the user is unnamed.
    let mut rules: Vec<(&str, Vec<&str>, bool)> = Vec::new();
    let mut when_pending = false;
    let last = blocks.len().saturating_sub(1);
    for (at, block) in blocks.into_iter().enumerate() {
        match block {
            OldBlock::Rule { id, body } => {
                rules.push((id, body, std::mem::take(&mut when_pending)));
            }
            OldBlock::Text(mut lines) => {
                if let Some((_, _, true)) = rules.last()
                    && let Some(i) = lines.iter().position(|l| !l.trim().is_empty())
                    && lines.get(i).map(|l| l.trim()) == Some(OLD_WHEN_CLOSE)
                {
                    lines.remove(i);
                }
                if at != last
                    && let Some(i) = lines.iter().rposition(|l| !l.trim().is_empty())
                    && lines.get(i).map(|l| l.trim()) == Some(OLD_WHEN_OPEN)
                {
                    lines.remove(i);
                    when_pending = true;
                }
                match rules.last_mut() {
                    None => header = lines,
                    Some(_) if at == last => footer = lines,
                    Some((_, body, _)) => {
                        if !trimmed(&lines).is_empty() {
                            body.push("");
                            body.extend(lines);
                        }
                    }
                }
            }
        }
    }
    if id == "worker"
        && trimmed(&footer).is_empty()
        && rules
            .last()
            .is_some_and(|(rule, _, when)| *rule == "start" && !when)
        && let Some((_, body, _)) = rules.pop()
    {
        footer = body;
    }
    let block = |lines: &[&str]| {
        let text = trimmed(lines);
        (!text.is_empty()).then(|| {
            let mut t = toml::Table::new();
            t.insert("text".to_owned(), toml::Value::String(text));
            toml::Value::Table(t)
        })
    };
    let mut doc = toml::Table::new();
    if rules.is_empty() {
        let mut t = toml::Table::new();
        t.insert("text".to_owned(), toml::Value::String(text.to_owned()));
        doc.insert("header".to_owned(), toml::Value::Table(t));
    } else {
        if let Some(h) = block(&header) {
            doc.insert("header".to_owned(), h);
        }
        // A rule with no text rendered as two bare tags: nothing a session read, and no rule the TOML prompt can hold.
        let rules: Vec<toml::Value> = rules
            .into_iter()
            .filter(|(_, body, _)| !trimmed(body).is_empty())
            .map(|(rule, body, when)| {
                let mut t = toml::Table::new();
                t.insert("id".to_owned(), toml::Value::String(rule.to_owned()));
                if when {
                    t.insert(
                        "when".to_owned(),
                        toml::Value::String("user_unnamed".to_owned()),
                    );
                }
                t.insert("text".to_owned(), toml::Value::String(trimmed(&body)));
                toml::Value::Table(t)
            })
            .collect();
        doc.insert("rule".to_owned(), toml::Value::Array(rules));
        if let Some(f) = block(&footer) {
            doc.insert("footer".to_owned(), f);
        }
    }
    toml::to_string(&doc).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Rewrite every text `select` reads (its row's key, then the text) through `rewrite`, writing back the changed ones
/// by that key.
fn rewrite_texts(
    c: &Connection,
    select: &str,
    update: &str,
    rewrite: fn(&str) -> String,
) -> rusqlite::Result<()> {
    let rows: Vec<(rusqlite::types::Value, String)> = c
        .prepare(select)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut write = c.prepare(update)?;
    for (key, text) in rows {
        let renamed = rewrite(&text);
        if renamed != text {
            write.execute(rusqlite::params![renamed, key])?;
        }
    }
    Ok(())
}

/// A prompt placeholder's step 24 name: the lead's term is the main session's, an agent's is a session's, and the
/// lead's name is the main session's. None for every other placeholder.
fn renamed_placeholder(name: &str) -> Option<&'static str> {
    Some(match name {
        "t_lead" => "t_main_session",
        "t_lead_many" => "t_main_session_many",
        "T_lead" => "T_main_session",
        "T_lead_many" => "T_main_session_many",
        "a_lead" => "a_main_session",
        "A_lead" => "A_main_session",
        "t_agent" => "t_session",
        "t_agent_many" => "t_session_many",
        "T_agent" => "T_session",
        "T_agent_many" => "T_session_many",
        "a_agent" => "a_session",
        "A_agent" => "A_session",
        "LEAD" => "MAIN",
        _ => return None,
    })
}

/// `text` with every `{{ name }}` whose whole name `renamed_placeholder` renames under its new name, the braces and
/// the spaces inside them kept.
fn rename_placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let (before, after) = rest.split_at(open + 2);
        out.push_str(before);
        rest = after;
        let Some(close) = rest.find("}}") else { break };
        let (inner, closing) = rest.split_at(close);
        let name = inner.trim();
        if let Some(new) = renamed_placeholder(name) {
            let start = inner.len() - inner.trim_start().len();
            let (space_before, tail) = inner.split_at(start);
            out.push_str(space_before);
            out.push_str(new);
            out.push_str(tail.get(name.len()..).unwrap_or_default());
            rest = closing;
        }
    }
    out.push_str(rest);
    out
}

/// A stored schedule (`;`-separated five-field crontabs, read the way `APScheduler` read them) in croner's crontab, the
/// same fire times: day-of-week numbers move from 0 = Monday to 1 = Monday … 7 = Sunday (a `*/step` there is
/// `1-7/step`), a name range ending on Sunday is numbers (`sat-sun` → `6-7`), `last` in day of month is `L`, and a
/// bare `a/step` is `a-<field's last>/step`. A part that is not five fields, refused by both, stays as written; a
/// schedule with nothing to rewrite is returned as is.
fn croner_schedule(schedule: &str) -> String {
    let mut changed = false;
    let parts: Vec<String> = schedule
        .split(';')
        .map(|part| {
            let fields: Vec<&str> = part.split_whitespace().collect();
            let [minute, hour, day, month, dow] = fields.as_slice() else {
                return part.trim().to_owned();
            };
            let new = [
                field(minute, 59, crontab_item),
                field(hour, 23, crontab_item),
                field(day, 31, day_item),
                field(month, 12, crontab_item),
                field(dow, 7, dow_item),
            ];
            if new.iter().zip(&fields).any(|(n, o)| n != o) {
                changed = true;
            }
            new.join(" ")
        })
        .collect();
    if changed {
        parts.join("; ")
    } else {
        schedule.to_owned()
    }
}

/// A field's comma-separated items, each through `item` (given the field's last value).
fn field(text: &str, last: u32, item: fn(&str, u32) -> String) -> String {
    text.split(',')
        .map(|one| item(one, last))
        .collect::<Vec<_>>()
        .join(",")
}

/// `a/step` → `a-<last>/step`; anything else as written.
fn crontab_item(item: &str, last: u32) -> String {
    match item.split_once('/') {
        Some((start, step)) if !start.contains('-') && start != "*" => {
            format!("{start}-{last}/{step}")
        }
        _ => item.to_owned(),
    }
}

fn day_item(item: &str, last: u32) -> String {
    if item.eq_ignore_ascii_case("last") {
        return "L".to_owned();
    }
    crontab_item(item, last)
}

const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// One day-of-week item from `APScheduler`'s 0 = Monday to croner's 1 = Monday … 7 = Sunday.
fn dow_item(item: &str, last: u32) -> String {
    let (range, step) = match item.split_once('/') {
        Some((range, step)) => (range, Some(step)),
        None => (item, None),
    };
    let shifted = |n: &str| n.parse::<u32>().map(|n| (n + 1).to_string()).ok();
    let number = |name: &str| {
        WEEKDAYS
            .iter()
            .zip(1..)
            .find(|(day, _)| day.eq_ignore_ascii_case(name))
            .map(|(_, n): (_, u32)| n.to_string())
    };
    let range = match range.split_once('-') {
        _ if range == "*" => match step {
            Some(_) => format!("1-{last}"),
            None => "*".to_owned(),
        },
        Some((a, b)) => match (shifted(a), shifted(b)) {
            (Some(a), Some(b)) => format!("{a}-{b}"),
            _ if b.eq_ignore_ascii_case("sun") => match number(a) {
                Some(a) => format!("{a}-{last}"),
                None => range.to_owned(),
            },
            _ => range.to_owned(),
        },
        None => match (shifted(range), step) {
            (Some(a), Some(_)) => format!("{a}-{last}"),
            (Some(a), None) => a,
            (None, _) => range.to_owned(),
        },
    };
    match step {
        Some(step) => format!("{range}/{step}"),
        None => range,
    }
}

/// A stored Liquid template in Jinja's tags, the text between them kept: `unless x` → `if not (x)`, `endunless` →
/// `endif`, `elsif` → `elif`, a `comment` block and a `#` tag → `{# … #}`, whitespace control kept. A `raw` block is
/// copied as written, and so is a comment's body but for a `#}` in it, broken up (`# }`) so it cannot end the Jinja
/// comment early; filters and anything else stay as they are.
fn jinja_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut raw = false;
    let mut comment = false;
    while let Some(open) = rest.find("{%") {
        let Some(len) = rest.get(open..).and_then(|tag| tag.find("%}")) else {
            break;
        };
        let (before, tag) = rest.split_at(open);
        let (tag, after) = tag.split_at(len + 2);
        rest = after;
        if comment {
            out.push_str(&before.replace("#}", "# }"));
        } else {
            out.push_str(before);
        }
        let inner = tag.get(2..tag.len() - 2).unwrap_or_default();
        let (lead, inner) = match inner.strip_prefix('-') {
            Some(inner) => ("-", inner),
            None => ("", inner),
        };
        let (inner, trail) = match inner.strip_suffix('-') {
            Some(inner) => (inner, "-"),
            None => (inner, ""),
        };
        let words = inner.trim();
        let (name, args) = words.split_once(char::is_whitespace).unwrap_or((words, ""));
        let args = args.trim();
        if raw {
            raw = name != "endraw";
            out.push_str(tag);
            continue;
        }
        if comment && name != "endcomment" {
            out.push_str(&tag.replace("#}", "# }"));
            continue;
        }
        let jinja = match name {
            "raw" => {
                raw = true;
                None
            }
            "unless" => Some(format!("{{%{lead} if not ({args}) {trail}%}}")),
            "endunless" => Some(format!("{{%{lead} endif {trail}%}}")),
            "elsif" => Some(format!("{{%{lead} elif {args} {trail}%}}")),
            "comment" => {
                comment = true;
                Some(format!("{{#{lead}"))
            }
            "endcomment" => {
                comment = false;
                Some(format!("{trail}#}}"))
            }
            _ if name.starts_with('#') => {
                let note = words.trim_start_matches('#').trim().replace("#}", "# }");
                Some(format!("{{#{lead} {note} {trail}#}}"))
            }
            _ => None,
        };
        out.push_str(jinja.as_deref().unwrap_or(tag));
    }
    if comment {
        out.push_str(&rest.replace("#}", "# }"));
    } else {
        out.push_str(rest);
    }
    out
}

/// The step-86 tables.
const PROMPT_LAYER_TABLES: &str = "
    CREATE TABLE parts (
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        id TEXT NOT NULL,
        title TEXT NOT NULL,
        scope TEXT NOT NULL CHECK (scope IN ('shared','local')),
        role TEXT,
        kind TEXT NOT NULL CHECK (kind IN ('ruled','prose')),
        forked_from TEXT,
        forked_rev INTEGER,
        created_ts REAL NOT NULL,
        deleted_ts REAL,
        CHECK ((scope = 'local') = (role IS NOT NULL)),
        PRIMARY KEY (workspace, id)
    );
    CREATE TABLE part_blocks (
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        part TEXT NOT NULL,
        block TEXT NOT NULL CHECK (block IN ('header','footer','body')),
        text TEXT NOT NULL,
        base_hash TEXT,
        set_ts REAL NOT NULL,
        PRIMARY KEY (workspace, part, block)
    );
    CREATE TABLE part_rules (
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        part TEXT NOT NULL,
        id TEXT NOT NULL,
        origin TEXT NOT NULL CHECK (origin IN ('repo','workspace')),
        text TEXT,
        active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
        examples TEXT,
        when_flag TEXT CHECK (when_flag IN ('always','user_unnamed')),
        after TEXT,
        base_after TEXT,
        base_hash TEXT,
        told_hash TEXT,
        set_ts REAL NOT NULL,
        CHECK (origin = 'repo' OR text IS NOT NULL),
        PRIMARY KEY (workspace, part, id)
    );
    CREATE TABLE role_stacks (
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        role TEXT NOT NULL,
        includes TEXT NOT NULL,
        base_hash TEXT,
        set_ts REAL NOT NULL,
        PRIMARY KEY (workspace, role)
    );
    CREATE TABLE part_revisions (
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        part TEXT NOT NULL,
        rev INTEGER NOT NULL,
        snapshot TEXT NOT NULL,
        by TEXT NOT NULL,
        note TEXT,
        ts REAL NOT NULL,
        PRIMARY KEY (workspace, part, rev)
    );";

/// The ruled parts step 87 reads a layer over, and the text the binary running it ships for each: the layer is a
/// delta over that text, so it is the running binary's whatever release runs the step. The sweeper's and the
/// reviewer's parts are gone: their overrides stay in `prompt_overrides` until steps 110 and 123 delete them.
const SHIPPED_RULED: [(&str, &str); 6] = [
    (
        "common",
        include_str!("../../overlord/templates/common.toml"),
    ),
    ("merge", include_str!("../../overlord/templates/merge.toml")),
    (
        "lead-system",
        include_str!("../../overlord/templates/lead-system.toml"),
    ),
    (
        "worker",
        include_str!("../../overlord/templates/worker.toml"),
    ),
    (
        "documentalist",
        include_str!("../../overlord/templates/documentalist.toml"),
    ),
    (
        "orchestrator",
        include_str!("../../overlord/templates/orchestrator.toml"),
    ),
];

/// The Lead Personality: prose, its override the part's whole text.
const PROSE_PART: &str = "lead-personality";

/// The part the main session's amendments edited.
const AMENDED_PART: &str = "worker";

fn step_error(e: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

/// One row of `rule_amendments`.
struct OldAmendment {
    id: String,
    text: String,
    added: bool,
    base_hash: Option<String>,
    told_hash: Option<String>,
    set_ts: f64,
}

/// One override of a session prompt.
struct OldOverride {
    text: String,
    set_ts: f64,
}

/// Write `layer` as `workspace`'s layer over `part`, and its first revision.
fn write_layer(
    c: &Connection,
    workspace: &str,
    part: &str,
    layer: &overlord_core::prompt_layer::Layer,
) -> rusqlite::Result<()> {
    let blocks = [
        ("header", &layer.header),
        ("footer", &layer.footer),
        ("body", &layer.body),
    ];
    for (name, block) in blocks {
        if let Some(b) = block {
            c.execute(
                "INSERT INTO part_blocks (workspace, part, block, text, base_hash, set_ts) VALUES (?, ?, ?, ?, ?, ?)",
                rusqlite::params![workspace, part, name, b.text, b.base_hash, b.set_ts],
            )?;
        }
    }
    for r in &layer.rules {
        let examples = r
            .examples
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(step_error)?;
        c.execute(
            "INSERT INTO part_rules (workspace, part, id, origin, text, active, examples, when_flag, after, base_after,
                                     base_hash, told_hash, set_ts)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                workspace,
                part,
                r.id,
                r.origin.name(),
                r.text,
                i64::from(r.active),
                examples,
                r.when.map(overlord_core::prompt_layer::RuleWhen::name),
                r.place.to_column(),
                r.base_after.as_ref().and_then(overlord_core::prompt_layer::Place::to_column),
                r.base_hash,
                r.told_hash,
                r.set_ts,
            ],
        )?;
    }
    let ts = layer
        .rules
        .iter()
        .map(|r| r.set_ts)
        .chain(
            [&layer.header, &layer.footer, &layer.body]
                .into_iter()
                .flatten()
                .map(|b| b.set_ts),
        )
        .fold(0.0_f64, f64::max);
    c.execute(
        "INSERT INTO part_revisions (workspace, part, rev, snapshot, by, note, ts) VALUES (?, ?, 1, ?, 'migration', ?, ?)",
        rusqlite::params![
            workspace,
            part,
            serde_json::to_string(layer).map_err(step_error)?,
            "the override and amendments set before parts",
            ts,
        ],
    )?;
    Ok(())
}

/// `doc` with the main session's amendments as the renderer applied them before step 87: an amendment of a rule `doc`
/// reads replaces its text (examples kept); an added one it lacks is read after its rules, by id; any other is not read.
fn with_amendments(
    mut doc: overlord_core::prompt_doc::PromptDoc,
    list: &[OldAmendment],
) -> overlord_core::prompt_doc::PromptDoc {
    for a in list {
        if let Some(rule) = doc.rules.iter_mut().find(|r| r.id == a.id) {
            rule.body.clone_from(&a.text);
        } else if a.added {
            doc.rules.push(overlord_core::prompt_doc::Rule {
                id: a.id.clone(),
                when: None,
                body: a.text.clone(),
                examples: Vec::new(),
            });
        }
    }
    doc
}

/// Step 87: the tables, then each workspace's layer over every part an override or an amendment changed. A ruled part
/// reads its override's TOML (an override the parser refuses stays in `prompt_overrides`, which `overlord prompt` still
/// names, and the shipped part runs as before), the worker's amendments applied over it, and stores the [`delta`] from
/// the shipped part: the part renders exactly what it rendered. Each amendment keeps its row, its hashes and time; one
/// of a rule no prompt reads any more is stored too, and from now on read where a dropped repo rule's text is read
/// (last). A global override is copied into every workspace; with none, the overrides stay.
///
/// [`delta`]: overlord_core::prompt_layer::delta
fn prompt_layers(c: &Connection) -> rusqlite::Result<()> {
    use overlord_core::prompt_doc::PromptDoc;
    use overlord_core::prompt_layer::{
        Layer, Origin, Place, RuleLayer, delta, delta_prose, shipped_place,
    };
    c.execute_batch(PROMPT_LAYER_TABLES)?;
    let workspaces: Vec<String> = c
        .prepare("SELECT key FROM workspaces ORDER BY key")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let overrides: BTreeMap<String, OldOverride> = c
        .prepare("SELECT id, text, set_ts FROM prompt_overrides")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                OldOverride {
                    text: r.get(1)?,
                    set_ts: r.get(2)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut converted: Vec<&str> = Vec::new();
    for ws in &workspaces {
        let amendments: Vec<OldAmendment> = c
            .prepare(
                "SELECT id, text, added, base_hash, told_hash, set_ts FROM rule_amendments WHERE workspace=? ORDER BY id",
            )?
            .query_map([ws], |r| {
                Ok(OldAmendment {
                    id: r.get(0)?,
                    text: r.get(1)?,
                    added: r.get::<_, i64>(2)? == 1,
                    base_hash: r.get(3)?,
                    told_hash: r.get(4)?,
                    set_ts: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (part, shipped_text) in SHIPPED_RULED {
            let shipped = PromptDoc::parse(shipped_text).map_err(|e| {
                step_error(std::io::Error::other(format!(
                    "the shipped {part} prompt: {e}"
                )))
            })?;
            let over = overrides
                .get(part)
                .and_then(|o| PromptDoc::parse(&o.text).ok().map(|doc| (doc, o.set_ts)));
            let list: &[OldAmendment] = if part == AMENDED_PART {
                &amendments
            } else {
                &[]
            };
            if over.is_none() && list.is_empty() {
                continue;
            }
            let base = over
                .as_ref()
                .map_or_else(|| shipped.clone(), |(doc, _)| doc.clone());
            let mut layer: Layer = delta(&shipped, &with_amendments(base, list));
            let over_ts = over.as_ref().map_or(0.0, |(_, ts)| *ts);
            if let Some(b) = layer.header.as_mut() {
                b.set_ts = over_ts;
            }
            if let Some(b) = layer.footer.as_mut() {
                b.set_ts = over_ts;
            }
            for r in &mut layer.rules {
                r.set_ts = over_ts;
            }
            for a in list {
                if !layer.rules.iter().any(|r| r.id == a.id) {
                    layer.rules.push(RuleLayer {
                        id: a.id.clone(),
                        origin: if a.added && shipped_place(&shipped, &a.id).is_none() {
                            Origin::Workspace
                        } else {
                            Origin::Repo
                        },
                        text: None,
                        active: true,
                        examples: None,
                        when: None,
                        place: Place::Shipped,
                        base_after: shipped_place(&shipped, &a.id),
                        base_hash: None,
                        told_hash: None,
                        set_ts: 0.0,
                    });
                    layer.rules.sort_by(|x, y| x.id.cmp(&y.id));
                }
                let row = layer
                    .rules
                    .iter_mut()
                    .find(|r| r.id == a.id)
                    .ok_or_else(|| step_error(std::io::Error::other("a pushed row is gone")))?;
                row.text = Some(a.text.clone());
                row.base_hash.clone_from(&a.base_hash);
                row.told_hash.clone_from(&a.told_hash);
                row.set_ts = a.set_ts;
            }
            write_layer(c, ws, part, &layer)?;
            if over.is_some() && !converted.contains(&part) {
                converted.push(part);
            }
        }
        if let Some(o) = overrides.get(PROSE_PART) {
            let mut layer = delta_prose(
                include_str!("../../overlord/templates/lead-personality.md"),
                &o.text,
            );
            if let Some(b) = layer.body.as_mut() {
                b.set_ts = o.set_ts;
                write_layer(c, ws, PROSE_PART, &layer)?;
            }
            if !converted.contains(&PROSE_PART) {
                converted.push(PROSE_PART);
            }
        }
    }
    for part in converted {
        c.execute("DELETE FROM prompt_overrides WHERE id=?", [part])?;
    }
    c.execute_batch("DROP TABLE rule_amendments;")
}

/// The role parts that read `{{ PEERS_START }}` before step 89: the shared part Peers now places it, so their `peers`
/// rule went.
const PEERS_LEFT: [&str; 5] = [
    "worker",
    "documentalist",
    "reviewer",
    "orchestrator",
    "sweeper",
];

/// The worker's rules step 89 moved to a shared part, that part, and where the rule stands in it (`^`: first).
const MOVED_RULES: [(&str, &str, &str); 4] = [
    ("gate", "delivery-basics", "^"),
    ("pr-titles", "delivery-basics", "gate"),
    ("speed-over-history", "delivery-basics", "pr-titles"),
    ("delegate-to-omp", "delegate-to-omp", "^"),
];

/// A rule a role part lost in step 89 and the rule before it there: a row placed after the lost one is placed after the
/// one before it, where it read.
const LOST_ANCHORS: [(&str, &str, &str); 9] = [
    ("worker", "peers", "ask"),
    ("worker", "speed-over-history", "reply-lines"),
    ("worker", "gate", "agent-native-code"),
    ("worker", "pr-titles", "merge"),
    ("worker", "delegate-to-omp", "design"),
    ("documentalist", "peers", "truth"),
    ("reviewer", "peers", "workspace-dir"),
    ("orchestrator", "peers", "workspace-dir"),
    ("sweeper", "peers", "never-ask"),
];

/// The parts step 89 ships, whose ids a workspace part may already have.
const SHIPPED_IN_89: [&str; 3] = ["peers", "delivery-basics", "delegate-to-omp"];

/// The shared parts step 89 added to each role's shipped stack, in the order it reads them, right before its own parts.
const ADDED_PARTS: [(&str, &[&str]); 6] = [
    ("lead", &["delegate-to-omp"]),
    ("worker", &["peers", "delivery-basics", "delegate-to-omp"]),
    ("documentalist", &["peers"]),
    ("reviewer", &["peers", "delivery-basics"]),
    ("orchestrator", &["peers", "delivery-basics"]),
    ("sweeper", &["peers"]),
];

/// The note of each revision step 89 writes.
const SHARED_PARTS_NOTE: &str = "the shared parts Peers, Delivery basics and Delegate to omp took their rules out of the role parts";

/// Now, as the revisions' `ts` holds it: seconds since the epoch.
const NOW_SQL: &str = "(julianday('now') - 2440587.5) * 86400.0";

/// Whether `line` is the peers rule's placeholder alone: `{{ PEERS_START }}`, or a step `N. {{ PEERS_START }}`.
fn is_peers_line(line: &str) -> bool {
    let line = line.trim_end();
    let rest = match line.split_once(". ") {
        Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => line,
    };
    rest == "{{ PEERS_START }}"
}

/// `text` without its peers lines ([`is_peers_line`]), every other line as it was; `None` when it has none.
fn without_peers_lines(text: &str) -> Option<String> {
    if !text.split('\n').any(is_peers_line) {
        return None;
    }
    Some(
        text.split('\n')
            .filter(|l| !is_peers_line(l))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// `workspace`'s layer over `part`, read from its rows as the renderer reads it then (step 89's own copy: a step never
/// changes, the renderer may).
fn read_layer(
    c: &Connection,
    workspace: &str,
    part: &str,
) -> rusqlite::Result<overlord_core::prompt_layer::Layer> {
    use overlord_core::prompt_layer::{BlockLayer, Layer, Origin, Place, RuleLayer, RuleWhen};
    let bad =
        |what: String| step_error(std::io::Error::other(format!("{workspace} {part}: {what}")));
    let mut layer = Layer::default();
    let blocks = c
        .prepare(
            "SELECT block, text, base_hash, set_ts FROM part_blocks WHERE workspace=? AND part=?",
        )?
        .query_map([workspace, part], |r| {
            Ok((
                r.get::<_, String>(0)?,
                BlockLayer {
                    text: r.get(1)?,
                    base_hash: r.get(2)?,
                    set_ts: r.get(3)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, block) in blocks {
        match name.as_str() {
            "header" => layer.header = Some(block),
            "footer" => layer.footer = Some(block),
            "body" => layer.body = Some(block),
            other => return Err(bad(format!("block {other}"))),
        }
    }
    let rows = c
        .prepare(
            "SELECT id, origin, text, active, examples, when_flag, after, base_after, base_hash, told_hash, set_ts
               FROM part_rules WHERE workspace=? AND part=? ORDER BY id",
        )?
        .query_map([workspace, part], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, f64>(10)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (
        id,
        origin,
        text,
        active,
        examples,
        when,
        after,
        base_after,
        base_hash,
        told_hash,
        set_ts,
    ) in rows
    {
        let origin = Origin::parse(&origin).ok_or_else(|| bad(format!("{id}: origin {origin}")))?;
        let examples = examples
            .map(|e| serde_json::from_str(&e))
            .transpose()
            .map_err(|e| bad(format!("{id}: examples: {e}")))?;
        let when = when
            .map(|w| RuleWhen::parse(&w).ok_or_else(|| bad(format!("{id}: when {w}"))))
            .transpose()?;
        layer.rules.push(RuleLayer {
            origin,
            text,
            active: active == 1,
            examples,
            when,
            place: Place::from_column(after),
            base_after: base_after.map(|b| Place::from_column(Some(b))),
            base_hash,
            told_hash,
            set_ts,
            id,
        });
    }
    Ok(layer)
}

/// Append `workspace`'s revision of `part` holding its layer as its rows now read.
fn append_part_revision(c: &Connection, workspace: &str, part: &str) -> rusqlite::Result<()> {
    let snapshot = serde_json::to_string(&read_layer(c, workspace, part)?).map_err(step_error)?;
    c.execute(
        &format!(
            "INSERT INTO part_revisions (workspace, part, rev, snapshot, by, note, ts)
             SELECT ?1, ?2, coalesce(max(rev), 0) + 1, ?3, 'migration', ?4, {NOW_SQL}
               FROM part_revisions WHERE workspace = ?1 AND part = ?2"
        ),
        rusqlite::params![workspace, part, snapshot, SHARED_PARTS_NOTE],
    )?;
    Ok(())
}

/// Step 89, over each workspace's layers and stacks; a layer or stack it leaves as it was keeps its rows and revisions:
/// - a part the workspace made under an id the binary now ships ([`SHIPPED_IN_89`]), deleted or not, takes a free id
///   (`<id>-own`, then `-own-2`…) with its layer, revisions, forks and every stack reading it, so the shipped part
///   shadows none of it;
/// - a role part's `peers` row goes (Peers is Overlord's part, read by every role but the main session), and a line of
///   its own text that is only the peers placeholder ([`is_peers_line`]) goes with it, so the session does not read the
///   peers rule twice; a rule of the workspace's own left blank goes, a repo rule left blank is switched off. A part
///   the workspace made is held to the same, so a `peers` rule promoted into it is not read beside Peers;
/// - a worker row of a rule that moved ([`MOVED_RULES`]) moves to its new part's layer as the edit of a repo rule,
///   placed where the workspace placed it when that is among the new part's rules, else in its shipped place; one the
///   new part's layer already has is dropped;
/// - a row of a role part placed after a rule the part lost is placed after the rule before it ([`LOST_ANCHORS`]);
/// - a stack the workspace set gets the parts the shipped one gained ([`ADDED_PARTS`]) right before the role's own
///   parts (its shipped ones and the local ones the workspace made, forks included), and a moved rule it switched off
///   on the worker part stays off on its new part; `peers` switched off on a role part is dropped (Peers is read).
///
/// Each layer and stack it changes gets one revision by `migration`, so the one before it still holds what it was.
fn shared_parts(c: &Connection) -> rusqlite::Result<()> {
    let workspaces: Vec<String> = c
        .prepare("SELECT key FROM workspaces ORDER BY key")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for ws in workspaces.iter().map(String::as_str) {
        let renames = rename_shadowed_parts(c, ws)?;
        let mut peers_readers: Vec<String> = PEERS_LEFT.iter().map(|p| (*p).to_owned()).collect();
        peers_readers.extend(
            c.prepare("SELECT id FROM parts WHERE workspace=? ORDER BY id")?
                .query_map([ws], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
        let mut changed: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        for part in peers_readers.iter().map(String::as_str) {
            if c.execute(
                "DELETE FROM part_rules WHERE workspace=? AND part=? AND id='peers'",
                [ws, part],
            )? > 0
            {
                changed.insert(part);
            }
            let blocks: Vec<(String, String)> = c
                .prepare("SELECT block, text FROM part_blocks WHERE workspace=? AND part=?")?
                .query_map([ws, part], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (block, text) in blocks {
                if let Some(new) = without_peers_lines(&text) {
                    c.execute(
                        "UPDATE part_blocks SET text=? WHERE workspace=? AND part=? AND block=?",
                        [new.as_str(), ws, part, block.as_str()],
                    )?;
                    changed.insert(part);
                }
            }
            let rules: Vec<(String, String, String)> = c
                .prepare(
                    "SELECT id, origin, text FROM part_rules WHERE workspace=? AND part=? AND text IS NOT NULL",
                )?
                .query_map([ws, part], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, origin, text) in rules {
                let Some(new) = without_peers_lines(&text) else {
                    continue;
                };
                let args = [ws, part, id.as_str()];
                if !new.trim().is_empty() {
                    c.execute(
                        "UPDATE part_rules SET text=?1 WHERE workspace=?2 AND part=?3 AND id=?4",
                        [new.as_str(), args[0], args[1], args[2]],
                    )?;
                } else if origin == "workspace" {
                    c.execute(
                        "DELETE FROM part_rules WHERE workspace=? AND part=? AND id=?",
                        args,
                    )?;
                } else {
                    c.execute(
                        "UPDATE part_rules SET text=NULL, active=0 WHERE workspace=? AND part=? AND id=?",
                        args,
                    )?;
                }
                changed.insert(part);
            }
        }
        for (id, to, shipped_after) in MOVED_RULES {
            let theirs: Vec<&str> = MOVED_RULES
                .iter()
                .filter(|(_, t, _)| *t == to)
                .map(|(m, _, _)| *m)
                .chain(["^"])
                .collect();
            let after: Option<Option<String>> = c
                .query_row(
                    "SELECT after FROM part_rules WHERE workspace=? AND part='worker' AND id=?",
                    [ws, id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(after) = after else {
                continue;
            };
            let after = after.filter(|a| theirs.contains(&a.as_str()) && a != id);
            let moved = c.execute(
                "UPDATE OR IGNORE part_rules SET part=?, origin='repo', after=?, base_after=?
                  WHERE workspace=? AND part='worker' AND id=?",
                rusqlite::params![to, after, shipped_after, ws, id],
            )?;
            c.execute(
                "DELETE FROM part_rules WHERE workspace=? AND part='worker' AND id=?",
                [ws, id],
            )?;
            changed.insert("worker");
            if moved > 0 {
                changed.insert(to);
            }
        }
        for (part, lost, before) in LOST_ANCHORS {
            for column in ["after", "base_after"] {
                if c.execute(
                    &format!(
                        "UPDATE part_rules SET {column}=? WHERE workspace=? AND part=? AND {column}=?"
                    ),
                    [before, ws, part, lost],
                )? > 0
                {
                    changed.insert(part);
                }
            }
        }
        for part in changed {
            append_part_revision(c, ws, part)?;
        }
        shared_parts_stacks(c, ws, &renames)?;
    }
    Ok(())
}

/// Give each part workspace `ws` made under an id step 89 ships a free id, everywhere the id is a key: its row, its
/// layer, its revisions, the parts forked from it. The renames, for the stacks ([`shared_parts_stacks`]).
fn rename_shadowed_parts(c: &Connection, ws: &str) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut renames = BTreeMap::new();
    for old in SHIPPED_IN_89 {
        let made: Option<String> = c
            .query_row(
                "SELECT id FROM parts WHERE workspace=? AND id=?",
                [ws, old],
                |r| r.get(0),
            )
            .optional()?;
        if made.is_none() {
            continue;
        }
        let mut new = format!("{old}-own");
        let mut n = 1;
        while c
            .query_row(
                "SELECT 1 FROM parts WHERE workspace=? AND id=?",
                [ws, new.as_str()],
                |_| Ok(()),
            )
            .optional()?
            .is_some()
        {
            n += 1;
            new = format!("{old}-own-{n}");
        }
        for sql in [
            "UPDATE parts SET id=?1 WHERE workspace=?2 AND id=?3",
            "UPDATE parts SET forked_from=?1 WHERE workspace=?2 AND forked_from=?3",
            "UPDATE part_rules SET part=?1 WHERE workspace=?2 AND part=?3",
            "UPDATE part_blocks SET part=?1 WHERE workspace=?2 AND part=?3",
            "UPDATE part_revisions SET part=?1 WHERE workspace=?2 AND part=?3",
        ] {
            c.execute(sql, [new.as_str(), ws, old])?;
        }
        renames.insert(old.to_owned(), new);
    }
    Ok(renames)
}

/// Step 89 over the stacks workspace `ws` set ([`shared_parts`]); `renames` are the parts it gave a free id.
fn shared_parts_stacks(
    c: &Connection,
    ws: &str,
    renames: &BTreeMap<String, String>,
) -> rusqlite::Result<()> {
    use serde_json::{Value, json};
    let stacks: Vec<(String, String)> = c
        .prepare("SELECT role, includes FROM role_stacks WHERE workspace=? ORDER BY role")?
        .query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (role, includes) in stacks {
        let Some(added) = ADDED_PARTS
            .iter()
            .find(|(r, _)| *r == role)
            .map(|(_, a)| *a)
        else {
            continue;
        };
        let mut own: Vec<String> = if role == "lead" {
            vec!["lead-system".into(), "lead-personality".into()]
        } else {
            vec![role.clone()]
        };
        own.extend(
            c.prepare(
                "SELECT id FROM parts WHERE workspace=? AND scope='local' AND role=? AND deleted_ts IS NULL",
            )?
            .query_map([ws, role.as_str()], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?,
        );
        let before: Vec<Value> = serde_json::from_str(&includes).map_err(step_error)?;
        let mut list = before.clone();
        let mut moved_off: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for inc in &mut list {
            let Some(o) = inc.as_object_mut() else {
                continue;
            };
            let part = o
                .get("part")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if let Some(new) = renames.get(&part) {
                o.insert("part".into(), json!(new));
                continue;
            }
            let Some(off) = o.get_mut("disabledRules").and_then(Value::as_array_mut) else {
                continue;
            };
            off.retain(|r| {
                let id = r.as_str().unwrap_or_default();
                if id == "peers" && PEERS_LEFT.contains(&part.as_str()) {
                    return false;
                }
                match MOVED_RULES.iter().find(|(m, _, _)| *m == id) {
                    Some((_, to, _)) if part == "worker" => {
                        moved_off.entry(to).or_default().push(r.clone());
                        false
                    }
                    _ => true,
                }
            });
            if off.is_empty() {
                o.remove("disabledRules");
            }
        }
        let part_of = |v: &Value| v.get("part").and_then(Value::as_str).map(str::to_owned);
        for p in added {
            if list.iter().any(|v| part_of(v).as_deref() == Some(*p)) {
                continue;
            }
            let at = list
                .iter()
                .position(|v| part_of(v).is_some_and(|x| own.contains(&x)))
                .unwrap_or(list.len());
            list.insert(at, json!({ "part": p }));
        }
        for (to, ids) in moved_off {
            if let Some(o) = list
                .iter_mut()
                .find(|v| part_of(v).as_deref() == Some(to))
                .and_then(Value::as_object_mut)
            {
                let off = o.entry("disabledRules").or_insert_with(|| json!([]));
                if let Some(off) = off.as_array_mut() {
                    off.extend(
                        ids.into_iter()
                            .filter(|id| !off.contains(id))
                            .collect::<Vec<_>>(),
                    );
                }
            }
        }
        if list == before {
            continue;
        }
        let json = serde_json::to_string(&list).map_err(step_error)?;
        c.execute(
            "UPDATE role_stacks SET includes=? WHERE workspace=? AND role=?",
            [json.as_str(), ws, role.as_str()],
        )?;
        c.execute(
            &format!(
                "INSERT INTO role_stack_revisions (workspace, role, rev, includes, by, ts)
                 SELECT ?1, ?2, coalesce(max(rev), 0) + 1, ?3, 'migration', {NOW_SQL}
                   FROM role_stack_revisions WHERE workspace = ?1 AND role = ?2"
            ),
            [ws, role.as_str(), json.as_str()],
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::{croner_schedule, edit_table_sql, jinja_tags, rename_placeholders};
    use rusqlite::Connection;

    #[test]
    fn step_142_rekeys_attributable_chunks_without_rereading_and_keeps_ambiguous_chunks() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        crate::migrate(&conn, &super::MIGRATIONS[..141]).unwrap();
        conn.execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/w', 1, 1);
             INSERT INTO memory_files (workspace, path, size, mtime) VALUES
               ('/w', '/synthetic/absent/chat%.jsonl', 80, 5),
               ('/w', '/synthetic/a/chat%.jsonl:extra', 81, 6),
               ('/w', '/synthetic/b/chat%.jsonl:extra', 82, 7);
             INSERT INTO memory_docs (id, workspace, source, ref, text, ts, embedding, embedding_model) VALUES
               (10, '/w', 'session', 'chat%.jsonl:1#0', 'old cinnamon', 5, X'0000803F', 'fake'),
               (20, '/w', 'session', 'chat%.jsonl:extra:1#0', 'old vanilla', 6, X'0000803F', 'fake');",
        )
        .unwrap();
        crate::migrate(&conn, super::MIGRATIONS).unwrap();
        let (file_id, size, needs_read): (i64, i64, bool) = conn
            .query_row(
                "SELECT id, size, qualified=0 FROM memory_files
                 WHERE path='/synthetic/absent/chat%.jsonl'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((size, needs_read), (80, false));
        let get_hit = |word| -> (i64, String, String) {
            conn.query_row(
                "SELECT d.id, d.ref, hex(d.embedding) FROM memory_fts
                 JOIN memory_docs d ON d.id=memory_fts.rowid WHERE memory_fts MATCH ?",
                [word],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(
            get_hit("cinnamon"),
            (
                10,
                format!("@{file_id}/chat%.jsonl:1#0"),
                "0000803F".to_owned()
            )
        );
        assert_eq!(
            get_hit("vanilla"),
            (
                20,
                "chat%.jsonl:extra:1#0".to_owned(),
                "0000803F".to_owned()
            )
        );
        let legacy: i64 = conn
            .query_row(
                "SELECT count(*) FROM memory_files WHERE qualified=0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(legacy, 2);
    }

    #[test]
    fn step_138_clears_open_session_turn_started_cards_and_drops_will_not_fire() {
        let conn = Connection::open_in_memory().unwrap();
        // Migrate to the step before 138: the schema still has the `will_not_fire` column (added by 137).
        crate::migrate(&conn, &super::MIGRATIONS[..137]).unwrap();
        // Insert cards directly, without seeding the parent ticket.
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        for name in ["probe:session-turn-started", "probe:ticket-closed"] {
            conn.execute(
                "INSERT INTO blockers (workspace, slug, kind, name, prose, raised_by, raised_ts)
                 VALUES ('ws', 't', 'wait', ?1, 'p', 'Ann', 1.0)",
                [name],
            )
            .unwrap();
        }
        crate::migrate(&conn, super::MIGRATIONS).unwrap();
        // The turn-wait card is cleared as a migration hand-clear, still unwoken (the engine wakes its holder).
        let (cleared_by, outcome, cleared_ts, woken): (
            Option<String>,
            Option<String>,
            Option<f64>,
            Option<f64>,
        ) = conn
            .query_row(
                "SELECT cleared_by, outcome, cleared_ts, woken_ts FROM blockers WHERE name = 'probe:session-turn-started'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(cleared_by.as_deref(), Some("migration"));
        assert!(
            outcome
                .unwrap_or_default()
                .contains("session-turn-started wait was removed"),
        );
        assert!(cleared_ts.is_some());
        assert_eq!(woken, None);
        // An unrelated open card is left alone.
        let control: Option<f64> = conn
            .query_row(
                "SELECT cleared_ts FROM blockers WHERE name = 'probe:ticket-closed'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(control, None);
        // The dead column is gone.
        assert!(
            conn.prepare("SELECT will_not_fire FROM blockers").is_err(),
            "will_not_fire column should be dropped",
        );
    }

    #[test]
    fn an_edit_whose_text_is_not_in_the_table_is_refused_naming_the_table() {
        let c = Connection::open_in_memory().ok();
        let refused = c.as_ref().map(|c| {
            c.execute_batch("CREATE TABLE todos (x CHECK (x IN (0)))")
                .and_then(|()| {
                    edit_table_sql(c, "todos", "CHECK (x IN (9))", "CHECK (x IN (0,9))", 99)
                })
        });
        let message = match refused {
            Some(Err(rusqlite::Error::SqliteFailure(_, Some(message)))) => message,
            other => format!("{other:?}"),
        };
        assert_eq!(
            message,
            "migration 99: todos's CHECK not found (0 rows held CHECK (x IN (9)))"
        );
    }

    #[test]
    fn croner_schedule_moves_weekdays_last_and_open_steps_and_keeps_the_rest() {
        for (old, new) in [
            ("7 * * * *", "7 * * * *"),
            ("0 8-21 * * *; 0 0,3,6 * * *", "0 8-21 * * *; 0 0,3,6 * * *"),
            ("0 12 * * mon-fri", "0 12 * * mon-fri"),
            ("0 0 * * */2", "0 0 * * 1-7/2"),
            ("0 0 * * 0", "0 0 * * 1"),
            ("0 0 * * 5-6", "0 0 * * 6-7"),
            ("0 0 * * 1/3", "0 0 * * 2-7/3"),
            ("0 0 * * 0-4/2,6", "0 0 * * 1-5/2,7"),
            ("0 0 * * sat-sun", "0 0 * * 6-7"),
            ("0 0 last * *", "0 0 L * *"),
            ("5/15 3/6 2/10 1/2 *", "5-59/15 3-23/6 2-31/10 1-12/2 *"),
            ("0 8 * * *;0  9 * * *", "0 8 * * *;0  9 * * *"),
            ("not a cron", "not a cron"),
        ] {
            assert_eq!(croner_schedule(old), new, "{old:?}");
        }
    }

    #[test]
    fn jinja_tags_moves_liquid_only_tags_and_leaves_raw_alone() {
        assert_eq!(
            jinja_tags(
                "{%- unless a and b -%}x{% elsif c %}y{% endunless %} {% comment %}n{% endcomment %}{% # note %}\
                 {% raw %}{% unless z %}{% endraw %}{{ KEY }}"
            ),
            "{%- if not (a and b) -%}x{% elif c %}y{% endif %} {#n#}{# note #}\
             {% raw %}{% unless z %}{% endraw %}{{ KEY }}"
        );
        // Every tag in a raw block is kept, not only the first.
        assert_eq!(
            jinja_tags("{% raw %}{% unless a %}{% unless b %}{% endraw %}"),
            "{% raw %}{% unless a %}{% unless b %}{% endraw %}"
        );
        // A comment's body is kept, tags included, and cannot close the Jinja comment early.
        assert_eq!(
            jinja_tags("a{% comment %}x #} {% # y %}{% unless z %}{% endcomment %}b"),
            "a{#x # } {% # y %}{% unless z %}#}b"
        );
    }

    #[test]
    fn rename_placeholders_renames_whole_names_only() {
        assert_eq!(
            rename_placeholders("{{ t_lead }} {{t_agent_many}} {{ LEADER }}"),
            "{{ t_main_session }} {{t_session_many}} {{ LEADER }}"
        );
    }
}
