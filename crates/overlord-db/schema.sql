-- overlord's schema: the TS baseline's final schema at 798de05a (test/core/schema-v103.json, 103 migrations replayed
-- by `connect`), its `sqlite_master` sql verbatim: tables, then indexes, then triggers. `sqlite_sequence` and the
-- autoindexes are left out: SQLite creates them. Executed on an empty db it is step 1 exactly: the forward steps of
-- `overlord_db::MIGRATIONS` build every table, index and trigger added since, and the golden it was copied from is
-- no longer in the tree to compare against.
--
-- `PRAGMA user_version` counts schema steps: this file is step 1 (`overlord_db::SCHEMA_VERSION`), and forward
-- migrations are steps 2, 3, …. Like them it is append-only: a shipped step never changes, so an edit here reaches
-- fresh dbs and no live one. A change to the shape is a new step in `src/migrations.rs`.
--
-- The 6 triggers here are `src/state`'s `queue_view_shadow` and `upgrade_view_shadow` guards (layer 10 dropped
-- `ticket_view_shadow`'s three). Of those, step 29 drops `queue_view_shadow` and with it its three guards; live's
-- 7 triggers are the three `upgrade_view_shadow` guards, step 50's three `memory_fts` triggers on `memory_docs`
-- and step 54's `ticket_history_is_append_only`.

-- tables

CREATE TABLE "agents" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        name TEXT NOT NULL,
        pane TEXT,
        tab TEXT,
        brief TEXT,
        created_ts REAL NOT NULL,
        joined_ts REAL,
        last_activity_ts REAL,
        retired_ts REAL, brief_pending INTEGER NOT NULL DEFAULT 0, home TEXT, model TEXT, session TEXT, host TEXT NOT NULL DEFAULT 'herdr' CHECK (host IN ('herdr','rpc')), gone_ts REAL,
        PRIMARY KEY (workspace, name)
    );

CREATE TABLE anthropic_429_cursors (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key) ON DELETE CASCADE,
        name TEXT NOT NULL,
        value TEXT NOT NULL,
        PRIMARY KEY (workspace, name)
    );

CREATE TABLE anthropic_429_episodes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key) ON DELETE CASCADE,
        episode_key TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('usage','inference')),
        email TEXT,
        first_ts REAL NOT NULL,
        last_ts REAL NOT NULL,
        counts TEXT NOT NULL DEFAULT '{}',
        samples TEXT NOT NULL DEFAULT '[]',
        slug TEXT,
        told_ts REAL
    );

CREATE TABLE asks (
        id INTEGER PRIMARY KEY,
        agent TEXT NOT NULL,
        pid INTEGER NOT NULL,
        request TEXT NOT NULL,
        html TEXT NOT NULL,
        created_ts REAL NOT NULL,
        state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','answered','cancelled','gone')),
        answered_ts REAL,
        answer TEXT
    );

CREATE TABLE backups (
        id INTEGER PRIMARY KEY,
        started_ts REAL NOT NULL,
        ended_ts REAL NOT NULL,
        ok INTEGER NOT NULL,
        file TEXT,
        bytes INTEGER,
        error TEXT,
        detail TEXT NOT NULL DEFAULT '{}'
    );

CREATE TABLE "brief_notices" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        agent TEXT NOT NULL,
        brief TEXT NOT NULL,
        role TEXT,
        read_rules TEXT,
        changed TEXT NOT NULL,
        version INTEGER NOT NULL,
        changed_ts REAL NOT NULL,
        PRIMARY KEY (workspace, agent)
    );

CREATE TABLE cron_changes (id INTEGER PRIMARY KEY AUTOINCREMENT, job_id TEXT NOT NULL);

CREATE TABLE cron_schedule (job_id TEXT PRIMARY KEY, schedule TEXT NOT NULL, next_run REAL);

CREATE TABLE crons (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        name TEXT NOT NULL,
        schedule TEXT NOT NULL,
        action TEXT NOT NULL,
        args TEXT NOT NULL DEFAULT '{}',
        enabled INTEGER NOT NULL DEFAULT 1,
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        last_run_ts REAL,
        last_status TEXT, last_result TEXT, last_result_ts REAL,
        PRIMARY KEY (workspace, name)
    );

CREATE TABLE facts (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL,
        subject TEXT NOT NULL,
        kind TEXT NOT NULL,
        key TEXT NOT NULL,
        source_ts REAL,
        observed_ts REAL NOT NULL,
        by TEXT NOT NULL,
        schema INTEGER NOT NULL DEFAULT 1,
        body TEXT NOT NULL DEFAULT '{}',
        UNIQUE (workspace, subject, kind, key)
    );

CREATE TABLE footprint_commands (
        repo TEXT NOT NULL,
        file TEXT NOT NULL,
        name TEXT NOT NULL,
        file_blob TEXT NOT NULL,
        load TEXT NOT NULL,
        why TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (repo, file, name)
    );

CREATE TABLE footprint_repos (
        repo TEXT PRIMARY KEY,
        fingerprint TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT '' CHECK (status IN ('', 'ready', 'failed')),
        error TEXT NOT NULL DEFAULT '',
        tried TEXT NOT NULL DEFAULT '',
        attempts INTEGER NOT NULL DEFAULT 0,
        model TEXT NOT NULL DEFAULT '',
        analyzed_ts REAL,
        checked_ts REAL
    );

CREATE TABLE gmail_spend (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        account TEXT NOT NULL,
        second INTEGER NOT NULL,
        units INTEGER NOT NULL,
        PRIMARY KEY (workspace, account, second)
    );

CREATE TABLE id_seq (workspace TEXT PRIMARY KEY REFERENCES "workspaces"(key), last INTEGER NOT NULL);

CREATE TABLE idle_watches (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        agent TEXT NOT NULL,
        slug TEXT NOT NULL,
        nudged_ts REAL,
        PRIMARY KEY (workspace, agent, slug)
    );

CREATE TABLE janitor_reports (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        ts REAL NOT NULL,
        freed_bytes INTEGER NOT NULL DEFAULT 0,
        needs_loup INTEGER NOT NULL DEFAULT 0,
        errors INTEGER NOT NULL DEFAULT 0,
        started TEXT,
        finished TEXT,
        document TEXT NOT NULL
    );

CREATE TABLE "job_state" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        job TEXT NOT NULL CHECK (job IN ('supervisor','janitor')),
        last_end_ts REAL,
        PRIMARY KEY (workspace, job)
    );

CREATE TABLE jobs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        type TEXT NOT NULL,
        payload TEXT NOT NULL,
        enqueued REAL NOT NULL,
        deliveries INTEGER NOT NULL DEFAULT 0,
        claimed_by TEXT,
        claimed_ts REAL,
        error TEXT
    );

CREATE TABLE jobs_dead (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        job_id TEXT NOT NULL,
        type TEXT NOT NULL,
        payload TEXT NOT NULL,
        enqueued REAL NOT NULL,
        dead REAL NOT NULL,
        error TEXT NOT NULL
    );

CREATE TABLE lane_facts (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        repo TEXT NOT NULL,
        base TEXT NOT NULL,
        account TEXT NOT NULL,
        method TEXT NOT NULL CHECK (method IN ('merge','rebase','squash')),
        read_ts REAL NOT NULL,
        PRIMARY KEY (workspace, repo)
    );

CREATE TABLE "lead_digest" (
        workspace TEXT NOT NULL,
        message_id INTEGER NOT NULL,
        slug TEXT,
        kind TEXT NOT NULL,
        sender TEXT NOT NULL,
        line TEXT NOT NULL,
        ts REAL NOT NULL,
        digested_ts REAL,
        PRIMARY KEY (workspace, message_id)
    );

CREATE TABLE mail_agents (
        workspace TEXT NOT NULL,
        name TEXT NOT NULL,
        program TEXT NOT NULL,
        model TEXT NOT NULL,
        task TEXT NOT NULL,
        created_ts TEXT NOT NULL,
        retired_ts TEXT,
        PRIMARY KEY (workspace, name)
    );

CREATE TABLE mail_aliases (
        workspace TEXT NOT NULL,
        backend TEXT NOT NULL,
        name TEXT NOT NULL,
        alias TEXT NOT NULL,
        token TEXT,
        PRIMARY KEY (workspace, backend, name),
        UNIQUE (workspace, backend, alias)
    );

CREATE TABLE mail_deliveries (
        workspace TEXT NOT NULL,
        agent TEXT NOT NULL,
        message_id INTEGER NOT NULL REFERENCES mail_messages(id),
        kind TEXT NOT NULL CHECK (kind IN ('to', 'cc')),
        read_ts TEXT,
        ack_ts TEXT,
        PRIMARY KEY (workspace, agent, message_id)
    ) WITHOUT ROWID;

CREATE TABLE mail_messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL,
        sender TEXT NOT NULL,
        to_json TEXT NOT NULL,
        cc_json TEXT NOT NULL,
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        thread_id INTEGER NOT NULL,
        topic TEXT,
        importance TEXT NOT NULL,
        ack_required INTEGER NOT NULL,
        created_ts TEXT NOT NULL,
        idempotency_key TEXT
    );

CREATE TABLE merge_after (
        workspace TEXT NOT NULL,
        repo TEXT NOT NULL,
        pr INTEGER NOT NULL,
        dep_repo TEXT NOT NULL,
        dep_pr INTEGER NOT NULL,
        PRIMARY KEY (workspace, repo, pr, dep_repo, dep_pr)
    );

CREATE TABLE merge_event (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL,
        repo TEXT NOT NULL,
        pr INTEGER NOT NULL,
        ts REAL NOT NULL,
        kind TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT ''
    );

CREATE TABLE merge_plan (
        workspace TEXT NOT NULL,
        repo TEXT NOT NULL,
        base TEXT NOT NULL,
        plan TEXT NOT NULL,
        ts REAL NOT NULL,
        PRIMARY KEY (workspace, repo, base)
    );

CREATE TABLE merge_queue (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        repo TEXT NOT NULL,
        base TEXT NOT NULL,
        pr INTEGER NOT NULL,
        slug TEXT NOT NULL,
        head_sha TEXT NOT NULL,
        pos INTEGER NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0,
        phase TEXT NOT NULL DEFAULT 'queued'
          CHECK (phase IN ('queued','rebasing','ci','merging','base_ci','done')),
        fix_count INTEGER NOT NULL DEFAULT 0,
        rebase_count INTEGER NOT NULL DEFAULT 0,
        note TEXT NOT NULL DEFAULT '',
        enqueued_ts REAL NOT NULL,
        updated_ts REAL NOT NULL, reviewer TEXT, phase_ts REAL NOT NULL DEFAULT 0, reason TEXT,
        PRIMARY KEY (workspace, repo, pr)
    );

CREATE TABLE merge_reviews (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        repo TEXT NOT NULL,
        pr INTEGER NOT NULL,
        sha TEXT NOT NULL,
        reviewer TEXT NOT NULL,
        verdict TEXT NOT NULL CHECK (verdict IN ('approved','changes')),
        note TEXT NOT NULL DEFAULT '',
        ts REAL NOT NULL
    );

CREATE TABLE "pins" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        id TEXT NOT NULL,
        old_id TEXT,
        text TEXT NOT NULL,
        links TEXT NOT NULL DEFAULT '[]',
        cmd TEXT,
        level TEXT NOT NULL,
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        done_ts REAL, source TEXT,
        PRIMARY KEY (workspace, id)
    );

CREATE TABLE projector_token (id INTEGER PRIMARY KEY CHECK (id = 1));

CREATE TABLE queue_view_shadow (
          workspace TEXT NOT NULL, repo TEXT NOT NULL, pr INTEGER NOT NULL,
          state TEXT NOT NULL,
          columns TEXT NOT NULL,
          last_seq INTEGER NOT NULL,
          PRIMARY KEY (workspace, repo, pr)
      );

CREATE TABLE reply_drafts (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        todo_id TEXT NOT NULL,
        channel TEXT NOT NULL,
        msg_id TEXT NOT NULL,
        recipient TEXT NOT NULL,
        version INTEGER NOT NULL,
        option INTEGER NOT NULL,
        parent_id INTEGER REFERENCES reply_drafts(id),
        instruction TEXT,
        body TEXT NOT NULL,
        model TEXT NOT NULL,
        created_ts REAL NOT NULL,
        decision TEXT CHECK (decision IN ('sending', 'sent', 'copied', 'declined', 'failed')),
        decided_ts REAL,
        sent_id TEXT,
        error TEXT
    );

CREATE TABLE review_requests (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('merge')),
        slug TEXT NOT NULL,
        repo TEXT,
        pr INTEGER,
        sha TEXT,
        author TEXT,
        pinned TEXT,
        reviewer TEXT,
        seq REAL NOT NULL,
        state TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting','assigned','closed')),
        subject TEXT NOT NULL,
        body TEXT NOT NULL,
        created_ts REAL NOT NULL,
        assigned_ts REAL,
        closed_ts REAL,
        note TEXT NOT NULL DEFAULT ''
    );

CREATE TABLE reviewers (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        slot TEXT NOT NULL,
        agent TEXT NOT NULL,
        pane TEXT,
        tab TEXT,
        home TEXT,
        brief TEXT,
        session TEXT,
        model TEXT,
        host TEXT NOT NULL DEFAULT 'herdr' CHECK (host IN ('herdr','rpc')),
        created_ts REAL NOT NULL,
        idle_ts REAL NOT NULL DEFAULT 0,
        PRIMARY KEY (workspace, slot)
    );

CREATE TABLE rule_amendments (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        id TEXT NOT NULL,
        text TEXT NOT NULL,
        added INTEGER NOT NULL DEFAULT 0,
        base_hash TEXT,
        told_hash TEXT,
        set_ts REAL NOT NULL,
        PRIMARY KEY (workspace, id)
    );

CREATE TABLE scout_cursors (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        source TEXT NOT NULL,
        scope TEXT NOT NULL,
        cursor TEXT NOT NULL,
        updated_ts REAL NOT NULL,
        PRIMARY KEY (workspace, source, scope)
    );

CREATE TABLE scout_seen (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        source TEXT NOT NULL,
        msg_id TEXT NOT NULL,
        seen_ts REAL NOT NULL,
        PRIMARY KEY (workspace, source, msg_id)
    );

CREATE TABLE "scouts" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        source TEXT NOT NULL,
        agent TEXT NOT NULL,
        pane TEXT,
        tab TEXT,
        brief TEXT,
        created_ts REAL NOT NULL,
        last_wake_ts REAL,
        scan_start_ts REAL,
        scan_end_ts REAL,
        home TEXT,
        model TEXT,
        session TEXT,
        host TEXT NOT NULL DEFAULT 'herdr' CHECK (host IN ('herdr','rpc')),
        PRIMARY KEY (workspace, source)
    );

CREATE TABLE secret_events (
        id INTEGER PRIMARY KEY,
        scope TEXT NOT NULL,
        name TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('import', 'set', 'rotate', 'delete')),
        ts INTEGER NOT NULL,
        by TEXT NOT NULL,
        hint TEXT
    );

CREATE TABLE secrets (
        scope TEXT NOT NULL CHECK (scope IN ('perso', 'work')),
        name TEXT NOT NULL,
        sealed BLOB NOT NULL,
        hint TEXT,
        set_ts INTEGER NOT NULL,
        rotated_ts INTEGER NOT NULL,
        last_read_ts INTEGER,
        PRIMARY KEY (scope, name)
    );

CREATE TABLE settings (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        id TEXT NOT NULL,
        value TEXT NOT NULL,
        updated_ts REAL NOT NULL,
        PRIMARY KEY (workspace, id)
    );

CREATE TABLE strike_candidates (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        agent TEXT NOT NULL,
        subject TEXT,
        call TEXT NOT NULL,
        ts REAL NOT NULL,
        rule TEXT NOT NULL,
        command TEXT NOT NULL,
        told_ts REAL,
        strike INTEGER REFERENCES strikes(id),
        UNIQUE (workspace, agent, call, rule)
    );

CREATE TABLE strikes (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        agent TEXT NOT NULL,
        subject TEXT,
        ts REAL NOT NULL,
        rule TEXT NOT NULL,
        command TEXT NOT NULL
    , voided_ts REAL, voided_by TEXT, void_reason TEXT);

CREATE TABLE subject_alerts (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        slug TEXT NOT NULL,
        kind TEXT NOT NULL,
        since_ts REAL NOT NULL,
        detail TEXT NOT NULL,
        opened_ts REAL NOT NULL,
        cleared_ts REAL,
        cleared_by TEXT
    );

CREATE TABLE subject_notes (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES workspaces(key),
        slug TEXT NOT NULL,
        agent TEXT NOT NULL,
        text TEXT NOT NULL,
        ts REAL NOT NULL
    );

CREATE TABLE subjects (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        slug TEXT NOT NULL,
        id TEXT,
        old_id TEXT,
        title TEXT NOT NULL DEFAULT '',
        body TEXT NOT NULL DEFAULT '',
        agent TEXT,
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
        lead_ts REAL,
        PRIMARY KEY (workspace, slug),
        FOREIGN KEY (workspace, agent) REFERENCES "agents"(workspace, name)
    );

CREATE TABLE "supervisor_incidents" (
        workspace TEXT NOT NULL,
        agent TEXT NOT NULL,
        role TEXT NOT NULL,
        model TEXT,
        error TEXT NOT NULL,
        retries INTEGER NOT NULL DEFAULT 0,
        since_ts REAL NOT NULL,
        notified_ts REAL,
        cleared_ts REAL,
        PRIMARY KEY (workspace, agent)
    );

CREATE TABLE "supervisor_pushes" (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        kind TEXT NOT NULL CHECK (kind IN ('nudge','escalate','stuck','ship','blocked')),
        slug TEXT,
        agent TEXT,
        mark TEXT NOT NULL,
        text TEXT NOT NULL,
        message_id INTEGER,
        ts REAL NOT NULL
    );

CREATE TABLE "tasks" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        id TEXT NOT NULL,
        old_id TEXT,
        title TEXT NOT NULL,
        notes TEXT NOT NULL DEFAULT '',
        due TEXT,
        state TEXT NOT NULL CHECK (state IN ('open','done','dropped')),
        created_ts REAL NOT NULL,
        state_ts REAL NOT NULL,
        priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('urgent','normal')),
        PRIMARY KEY (workspace, id)
    );

CREATE TABLE "todo_events" (
        id INTEGER PRIMARY KEY,
        workspace TEXT NOT NULL,
        todo_id TEXT NOT NULL,
        ts REAL NOT NULL,
        state TEXT NOT NULL,
        postponed_until REAL,
        note TEXT NOT NULL DEFAULT '',
        source TEXT NOT NULL DEFAULT 'lead' CHECK (source IN ('lead','sync')),
        FOREIGN KEY (workspace, todo_id) REFERENCES todos(workspace, id)
    );

CREATE TABLE todo_proposals (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        workspace TEXT NOT NULL,
        id TEXT NOT NULL,
        level TEXT NOT NULL,
        title TEXT NOT NULL,
        source TEXT NOT NULL,
        evidence TEXT NOT NULL,
        proposer TEXT,
        ts REAL NOT NULL,
        UNIQUE (workspace, id)
    );

CREATE TABLE todo_sources (
        workspace TEXT NOT NULL,
        todo_id TEXT NOT NULL,
        channel TEXT NOT NULL,
        msg_id TEXT NOT NULL,
        permalink TEXT,
        sender TEXT,
        msg_ts REAL, chat TEXT,
        PRIMARY KEY (workspace, todo_id, channel, msg_id),
        FOREIGN KEY (workspace, todo_id) REFERENCES todos(workspace, id) ON DELETE CASCADE
    );

CREATE TABLE todo_subjects (
        workspace TEXT NOT NULL,
        todo_id TEXT NOT NULL,
        subject_slug TEXT NOT NULL,
        created_ts REAL NOT NULL,
        PRIMARY KEY (workspace, todo_id, subject_slug),
        FOREIGN KEY (workspace, todo_id) REFERENCES todos(workspace, id) ON DELETE CASCADE,
        FOREIGN KEY (workspace, subject_slug) REFERENCES subjects(workspace, slug) ON DELETE CASCADE
    );

CREATE TABLE todos (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        id TEXT NOT NULL,
        text TEXT NOT NULL,
        source TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN
            ('new','postponed','investigating','delegating','done','stale','ask','error','cancelled')),
        postponed_until REAL,
        note TEXT NOT NULL DEFAULT '',
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL, recorded_by TEXT, title TEXT NOT NULL DEFAULT '', level TEXT NOT NULL DEFAULT 'NONE'
      CHECK (level IN ('CRITICAL','HIGH','MEDIUM','LOW','NONE')), old_id TEXT, seen_ts REAL,
        PRIMARY KEY (workspace, id)
    );

CREATE TABLE triagers (
        workspace TEXT NOT NULL PRIMARY KEY REFERENCES "workspaces"(key),
        agent TEXT NOT NULL,
        pane TEXT,
        tab TEXT,
        home TEXT,
        brief TEXT,
        session TEXT,
        model TEXT,
        host TEXT NOT NULL DEFAULT 'herdr' CHECK (host IN ('herdr','rpc')),
        created_ts REAL NOT NULL
    );

CREATE TABLE upgrade_view_shadow (
          id INTEGER NOT NULL,
          state TEXT NOT NULL,
          columns TEXT NOT NULL,
          last_seq INTEGER NOT NULL,
          PRIMARY KEY (id)
      );

CREATE TABLE upgrades (
        id INTEGER PRIMARY KEY,
        target TEXT NOT NULL,
        by TEXT NOT NULL,
        armed_ts REAL,
        fire_ts REAL,
        requested_ts REAL,
        outcome TEXT,
        outcome_ts REAL,
        told TEXT
    , installed TEXT);

CREATE TABLE "waits" (
        workspace TEXT NOT NULL REFERENCES "workspaces"(key),
        slug TEXT NOT NULL,
        agent TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('merged','live','lead')),
        target TEXT NOT NULL DEFAULT '',
        declared_ts REAL NOT NULL,
        checked_ts REAL,
        held_ts REAL,
        evidence TEXT,
        released_ts REAL,
        woken_ts REAL,
        PRIMARY KEY (workspace, slug, kind, target)
    );

CREATE TABLE wake_cursors (field TEXT PRIMARY KEY, cursor INTEGER NOT NULL, ts REAL);

CREATE TABLE wake_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        agent TEXT NOT NULL,
        message_id INTEGER NOT NULL,
        subject TEXT,
        sender TEXT
    , quiet INTEGER NOT NULL DEFAULT 0);

CREATE TABLE web_audit (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        ts REAL NOT NULL,
        subject TEXT,
        verb TEXT NOT NULL,
        target TEXT,
        ip TEXT,
        outcome TEXT NOT NULL,
        detail TEXT
    );

CREATE TABLE web_challenges (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        created_ts REAL NOT NULL
    );

CREATE TABLE web_meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );

CREATE TABLE web_passkeys (
        id TEXT PRIMARY KEY,
        subject TEXT NOT NULL,
        cose TEXT NOT NULL,
        alg INTEGER NOT NULL,
        sign_count INTEGER NOT NULL,
        created_ts REAL NOT NULL
    );

CREATE TABLE web_sessions (
        id TEXT PRIMARY KEY,
        subject TEXT NOT NULL,
        csrf TEXT NOT NULL,
        created_ts REAL NOT NULL,
        expires_ts REAL NOT NULL,
        minted_ts REAL NOT NULL,
        prev_id TEXT,
        prev_until REAL
    );

CREATE TABLE "workspaces" (
        key TEXT PRIMARY KEY,
        lead TEXT NOT NULL,
        lead_pane TEXT,
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL
    , model TEXT, home TEXT, cwd TEXT, name TEXT, lead_session TEXT, brief_version INTEGER NOT NULL DEFAULT 1, stopped_ts REAL);

-- indexes

CREATE INDEX anthropic_429_by_key ON anthropic_429_episodes(workspace, episode_key, last_ts);

CREATE INDEX asks_pending ON asks(agent) WHERE state = 'pending';

CREATE INDEX janitor_reports_by_workspace ON janitor_reports(workspace, ts);

CREATE INDEX jobs_claim ON jobs(claimed_ts, id);

CREATE INDEX lead_digest_open ON lead_digest(workspace, digested_ts);

CREATE UNIQUE INDEX mail_messages_idempotency ON mail_messages (workspace, sender, idempotency_key)
        WHERE idempotency_key IS NOT NULL;

CREATE INDEX mail_messages_thread ON mail_messages (workspace, thread_id, id);

CREATE INDEX mail_messages_topic ON mail_messages (workspace, topic, id);

CREATE INDEX merge_after_dep ON merge_after(workspace, dep_repo, dep_pr);

CREATE INDEX merge_queue_lane ON merge_queue(workspace, repo, base, pos);

CREATE INDEX merge_reviews_head ON merge_reviews(workspace, repo, pr, sha, ts);

CREATE INDEX pins_open ON pins(workspace, done_ts);

CREATE UNIQUE INDEX pins_open_source ON pins(workspace, source) WHERE source IS NOT NULL AND done_ts IS NULL;

CREATE UNIQUE INDEX reply_drafts_by_message
        ON reply_drafts(workspace, todo_id, channel, msg_id, version, option);

CREATE INDEX review_requests_open ON review_requests(workspace, state, seq);

CREATE INDEX strikes_by_agent ON strikes(workspace, agent, subject);

CREATE UNIQUE INDEX subject_alerts_open ON subject_alerts(workspace, slug, kind) WHERE cleared_ts IS NULL;

CREATE INDEX subject_notes_by_subject ON subject_notes(workspace, slug, ts);

CREATE UNIQUE INDEX subjects_by_id ON subjects(workspace, id);

CREATE INDEX supervisor_pushes_by_kind ON supervisor_pushes(workspace, kind, ts);

CREATE INDEX tasks_by_state ON tasks(workspace, state);

CREATE INDEX todo_events_by_todo ON todo_events(workspace, todo_id, ts);

CREATE INDEX todo_sources_by_todo ON todo_sources (workspace, todo_id);

CREATE INDEX todo_subjects_by_subject ON todo_subjects (workspace, subject_slug);

CREATE INDEX todos_by_state ON todos(workspace, state);

CREATE INDEX web_sessions_subject ON web_sessions(subject);

CREATE UNIQUE INDEX workspaces_by_name ON workspaces(name) WHERE name IS NOT NULL;

-- triggers

CREATE TRIGGER queue_view_shadow_guard_delete BEFORE DELETE ON queue_view_shadow
        WHEN NOT EXISTS (SELECT 1 FROM projector_token)
        BEGIN SELECT RAISE(ABORT, 'queue_view_shadow is written only by the projector'); END;

CREATE TRIGGER queue_view_shadow_guard_insert BEFORE INSERT ON queue_view_shadow
        WHEN NOT EXISTS (SELECT 1 FROM projector_token)
        BEGIN SELECT RAISE(ABORT, 'queue_view_shadow is written only by the projector'); END;

CREATE TRIGGER queue_view_shadow_guard_update BEFORE UPDATE ON queue_view_shadow
        WHEN NOT EXISTS (SELECT 1 FROM projector_token)
        BEGIN SELECT RAISE(ABORT, 'queue_view_shadow is written only by the projector'); END;

CREATE TRIGGER upgrade_view_shadow_guard_delete BEFORE DELETE ON upgrade_view_shadow
        WHEN NOT EXISTS (SELECT 1 FROM projector_token)
        BEGIN SELECT RAISE(ABORT, 'upgrade_view_shadow is written only by the projector'); END;

CREATE TRIGGER upgrade_view_shadow_guard_insert BEFORE INSERT ON upgrade_view_shadow
        WHEN NOT EXISTS (SELECT 1 FROM projector_token)
        BEGIN SELECT RAISE(ABORT, 'upgrade_view_shadow is written only by the projector'); END;

CREATE TRIGGER upgrade_view_shadow_guard_update BEFORE UPDATE ON upgrade_view_shadow
        WHEN NOT EXISTS (SELECT 1 FROM projector_token)
        BEGIN SELECT RAISE(ABORT, 'upgrade_view_shadow is written only by the projector'); END;
