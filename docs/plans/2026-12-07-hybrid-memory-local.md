# Hybrid local memory Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox as you finish a step, and stop to ask
> if any step is unclear — never guess.

**Goal:** an in-process hybrid memory (BM25 + vectors, RRF, optional rerank) as the default `memory.backend`, with
`off` and the existing Hindsight client (`crates/overlord/src/hindsight/**`, unchanged) as the other two backends.

**Architecture:** a new `crates/overlord/src/memory/` domain over the workspace's own SQLite file: `memory_docs` holds
the curated corpus (subjects, subject notes, Keep in mind pins, optional session transcripts, retained items) with its
embedding as an f32 BLOB; `memory_fts` (FTS5, external content) is the lexical index. Retrieval runs FTS5 `bm25()` and a
brute-force cosine KNN in Rust, fuses them with Reciprocal Rank Fusion and optionally reranks the top with a local
cross-encoder. Embeddings come from an `Embedder` trait: fastembed (ONNX, CPU) or Mimic's `/v1/embeddings`.

**Tech Stack:** Rust 1.100, rusqlite 0.43 (bundled SQLite, FTS5), fastembed 7.8 (ort 2.0.0-rc.15; ORT static on macOS,
`load-dynamic` on Linux), tokio.

**Spec:** the ticket `hybrid-memory-local` brief (the owner's decision), reproduced in the pull request.

## Global Constraints

- `unsafe_code = "forbid"` workspace-wide (`Cargo.toml` `[workspace.lints.rust]`): no FFI registration of SQLite
  extensions, so **no sqlite-vec**; vectors are BLOBs and KNN is brute force (thousands of docs: one query is a few
  million multiply-adds).
- Workspace clippy is `pedantic` + `unwrap_used`/`expect_used`/`panic`/`indexing_slicing`/`as_conversions`/
  `cast_*` at `warn`, and `just check` runs `-D warnings`: no `as`, no `[i]`, no unwrap in non-test code (`f64::from`,
  `u32::try_from`, `slice.get(..)`, `chunks_exact(4)` + `f32::from_le_bytes`). Every pub type derives `Debug`
  (`missing_debug_implementations`); a trait object's trait has `Debug` as a supertrait, as `Hooks` does.
- Async seams return `crate::rpc::backend::BoxFuture<'a, T>`, i.e. `Pin<Box<dyn Future<Output = Result<T, Error>> + Send
  + 'a>>` with `overlord_core::Error` (`rpc/backend.rs:24`). A `rusqlite`/`Db` guard is never held across an await
  (`swarm::Swarm::db` doc); fastembed and file reads run in `tokio::task::spawn_blocking`.
- Default embedder BGE-small-en-v1.5 (384 dims, `EmbeddingModel::BGESmallENV15`, CLS pooling; model dim verified in
  fastembed 7.8.0 `models/text_embedding.rs`); default reranker Jina Reranker v1 Turbo EN
  (`RerankerModel::JINARerankerV1TurboEn`). Both are English models. The brief's figures (147 MB, ~40 ms per rerank on
  M-series; BGE reranker base 1.1 GB, ~570 ms) are **unverified**: Task 9 measures them. Loaded models stay resident
  until the daemon restarts (measure RSS in Task 9).
- **Models are cached under `<overlord root>/models`** (`overlord_core::version::overlord_root(env).join("models")`),
  not under the agent dir: `backup::snapshot::snapshot` copies the whole agent dir into a stage, tars, gzips and
  encrypts it (`backup/snapshot.rs:174-190`), so ~300 MB of re-downloadable weights would ride every backup. The root's
  `models/` survives upgrades (`versions/<v>` and `current` are siblings) and is on the Docker volume
  (`OVERLORD_ROOT=/home/overlord/.local/share/overlord`). fastembed's own default (`.fastembed_cache` in the cwd) is
  never used: always `with_cache_dir`.
- Linux loads ONNX Runtime ≥ 1.24 (fastembed enables ort's `api-24`; verified in fastembed 7.8.0's `Cargo.toml`) from
  `$ORT_DYLIB_PATH`, else `overlord_core::version::install_dir(env).join("lib/libonnxruntime.so")`; absent: no local
  embeddings and no local rerank. ort's implicit loader **panics** on a missing library (`ort-2.0.0-rc.15/src/lib.rs`
  `setup_api`), so the code calls `ort::init_from(path)` (returns `Result<_, LoadDynamicError>`, which also refuses a
  too-old library) only on an existing path, once per process (memoized result), before the first fastembed call. The
  Docker image ships Microsoft's 1.32.0 (glibc ≥ 2.28), sha256-pinned in the Dockerfile.
- No model, no ORT, no Mimic key, no Mimic route: lexical only, never an error; the reason is a `Status` the verbs print.
  `off`: no rows written, no job queued, verbs refuse cleanly.
- The query path (dispatch hook, `memory recall|search`) **never downloads**: it uses a local model only if a previous
  `Mode::Index` load left its marker in the cache (`Mode::Query`, Task 6). Only the `memory.index` job and `memory
  init` download (`Mode::Index`), once, behind a process-wide lock, with a 10-minute negative cache after a failure (no
  retry per dispatch). Loading cached weights on the first query costs a few hundred ms of the 10 s budget.
- The dispatch context block keeps `CONTEXT_FACTS = 8` (`hindsight::bank`) and a 10 s deadline (`bank::TIMEOUT`); past
  it, lexical results only. A hook never fails a dispatch: `Hooks::context_block`'s `Err` aborts the dispatch
  (`swarm/dispatch.rs:445-455` `undo`s), so the memory hooks log-and-skip and answer `Ok(String::new())`.
- Hooks off for `/test/…` keys and when `OVERLORD_HINDSIGHT=off`, whatever the backend (`hindsight::bank::hooks_enabled`,
  reused). The verbs are not gated by it (as today).
- Tests are unit tests next to the code or under `crates/overlord/src/tests/`; no test downloads a model or loads ORT
  (CI is Linux with `load-dynamic`, `.github/workflows/ci.yml`); fakes for `Embedder`, `Reranker`, Mimic's transport.
  Keep `local_model.rs` to the few lines only the real runtime can run (the workspace floor is 92 %, `justfile`
  `cov_floor`; `just test` also fails over its wall budget, default 60 s): the ORT path rule, the init and the two
  fastembed calls; everything else is testable with fakes.
- Rollout: the default flips from Hindsight to `local` for every existing workspace (no stored `memory.backend` row
  reads `local`, `store::stored::stored_choice`). A workspace that wants its bank keeps it with
  `overlord config set --id memory.backend --value hindsight`. Nothing is copied from a Hindsight bank to the local
  index, and switching backends deletes nothing (the `memory_docs` rows of derived sources are a cache; `retain` rows
  are primary data and are never deleted by a sync).
- Out of scope, decided: the sessions' default MCP servers (`session_mcp.rs:36-38`: `hindsight,exa`, …) still load the
  `hindsight` MCP server; `check_bank` in `store/workspaces.rs:123-141` (two keys that name one Hindsight bank) stays, whatever the backend.

---

### Task 1: dependencies and the Linux runtime library

**Files:** `Cargo.toml`, `crates/overlord/Cargo.toml`, `Cargo.lock`, `Dockerfile`

- [ ] Workspace dep `fastembed = { version = "=7.8.0", default-features = false, features = ["hf-hub-rustls-tls", "fancy-regex"] }`
      (`fancy-regex`: `tokenizers` needs one regex backend and `onig` would add a C build to the Docker cross build).
- [ ] `crates/overlord/Cargo.toml`: `fastembed.workspace = true`; macOS target adds feature
      `ort-download-binaries-rustls-tls` (pyke's static ORT, fetched at build time: the first macOS build needs the
      network, `packaging/release/build.sh` runs on the self-hosted macOS runner); Linux target adds `ort-load-dynamic`
      and `ort = { version = "=2.0.0-rc.15", default-features = false, features = ["load-dynamic", "std"] }` (named only
      for `init_from`; same exact pin as fastembed's, whose `ort` dep also enables `ndarray`, `std`, `api-24`).
- [ ] Regenerate `Cargo.lock` (`cargo update -p fastembed` or a `cargo check`): every recipe and the Dockerfile build
      with `--locked`.
- [ ] Check the lock: `cargo tree -p overlord -i native-tls` and `-i openssl-sys` print nothing (the workspace avoids
      OpenSSL). fastembed's `hf-hub-rustls-tls` only turns on `hf-hub/rustls-tls`, which reaches `reqwest`, not the
      `ureq` 3 path fastembed uses; the download's TLS is `ureq` 3's own default `rustls` feature, no native TLS (hf-hub 0.5.0 `Cargo.toml`). Confirm in
      Task 9 with one real download.
- [ ] Dockerfile tools stage: download `onnxruntime-linux-{aarch64,x64}-1.32.0.tgz`, check sha256
      (`81a46251…a1939` aarch64, `bb169b7e…bb503` x64: both equal GitHub's release digests), install
      `lib/libonnxruntime.so.1.32.0` as `/out/lib/libonnxruntime.so` (the archive's `libonnxruntime.so` is a symlink, so
      extract the versioned file's bytes); runtime stage copies it to `/opt/overlord/lib/` (`OVERLORD_INSTALL_DIR=/opt/overlord`).
      The pin lives in the Dockerfile `ARG`s only, not `packaging/pins.lock` (that file is the host installer's).

### Task 2: settings

**Files:** `crates/overlord/src/config/stored.rs`, `crates/overlord/src/config/settings.rs`,
`crates/overlord/src/tests/config_settings.rs`

**Produces:** `MEMORY_BACKEND = "memory.backend"` (`off|local|hindsight`, default `local`, submenu `options`),
`MEMORY_SESSIONS = "memory.sessions"` (`off|on`, default `off`, Switch), `MEMORY_EMBEDDER = "memory.embedder"`
(`local|api|off`, default `local`, submenu `options`), `MEMORY_RERANK = "memory.rerank"` (`on|off`, default `on`,
Switch); the last three `when: Some((MEMORY_BACKEND, "local"))`. Settings are **per workspace** (`settings` table,
PK `(workspace, id)`): every reader passes `key`. `Section::Roles`.

- [ ] Declare the four `StoredSpec`s in `STORED` (`stored.rs`) and list the ids in `model_rows`'s id loop in
      `settings.rs`, after `TITLES_MODEL`. `model_rows` ends with a stable `sort_by_key(section)`, so they land after
      `navigator.titles` among the Roles rows and before `cron.*`. The two submenu rows need `options` for every choice
      (`stored_control` makes `Control::Submenu` only then, else `Enum`).
- [ ] The notes say models are downloaded once under overlord's models directory (not "the agent directory").
- [ ] Tests (`config_settings.rs`): add the four ids to the Roles list in
      `the_models_page_holds_every_model_setting_and_roles_the_name_and_the_reviewer_pool`; add them to the `order` list
      of `the_rows_come_in_slot_order_…` between `"navigator.titles"` and `"cron.scan"`; one case that `memory.backend`
      reads `local` unset, stores `hindsight`, refuses `nope`, and that the three child rows carry
      `when == (memory.backend, local)`. `every_rows_control_is_one_its_editor_can_drive` and
      `every_row_with_a_default_has_an_unset_and_every_condition_names_a_row_…` already cover the generic shape.

### Task 3: migration 50

**Files:** `crates/overlord-db/src/migrations.rs`, `crates/overlord-db/src/tests/schema.rs`

`MIGRATIONS` has 49 steps (`// 49` is `merge_train_step`); this is step 50. It is additive: no `BACKED_UP_VERSIONS`
entry (those are 23 and 46, `lib.rs:90`), and a release rolled back over it opens the db as is (`lib.rs:5`).

**Produces:** `MEMORY_DOCS_TABLE`, `MEMORY_FTS_TABLE` (FTS5 `text`, `content='memory_docs'`, `content_rowid='id'`,
`tokenize="unicode61 remove_diacritics 2"`), triggers `MEMORY_FTS_INSERT|DELETE|UPDATE` (`memory_fts_ai|ad|au`, the
update one `AFTER UPDATE OF text`, so writing an embedding or tags never touches the index), `MEMORY_FILES_TABLE`.

`memory_docs`: `id INTEGER PRIMARY KEY, workspace TEXT NOT NULL REFERENCES workspaces(key), source TEXT NOT NULL CHECK
(source IN ('subject','note','pin','session','retain')), ref TEXT NOT NULL, text TEXT NOT NULL, tags TEXT NOT NULL
DEFAULT '[]', ts REAL NOT NULL, embedding BLOB, embedding_model TEXT, UNIQUE (workspace, source, ref)`. `tags` is a
sorted JSON array of strings; `embedding` is a unit vector as little-endian f32; `embedding_model` names what made it
(see Task 6). The FK has no `ON DELETE`, which is fine: no code deletes a workspace row.

`memory_files` (session-file cursors): `workspace, path, size, mtime`, PK `(workspace, path)`. `size` is the byte offset
after the last whole line consumed (not the file's size at stat time: a trailing half-written line is read next pass),
`mtime` the file's mtime at that read.

- [ ] Append the step as `// 50: …` in `MIGRATIONS` (one `execute_batch` of the five statements above).
- [ ] `DEVIATIONS` rows (`layer: "migration 50"`, `Change::Added`) in `tests/schema.rs` for **every** new
      `sqlite_master` row, 12 of them: `memory_docs`, `sqlite_autoindex_memory_docs_1`, `memory_fts`, the four FTS5
      shadow tables (`memory_fts_data`, `_idx`, `_docsize`, `_config`, with the exact `sql` SQLite stores for them),
      the three triggers, `memory_files`, `sqlite_autoindex_memory_files_1`. `a_fresh_db_has_the_baseline_schema_but_for_the_deviations`
      compares a fresh db with the TS golden plus these rows.
- [ ] A test that a doc insert, a text update and a delete each keep `memory_fts` matching (`MATCH` finds the new text,
      not the old), that updating only `embedding` leaves the index untouched, and that
      `INSERT INTO memory_fts(memory_fts) VALUES('integrity-check')` passes.

### Task 4: `memory` module root and `memory::query` — the pure parts

**Files:** `crates/overlord/src/lib.rs` (`pub mod memory;`, beside `pub mod hindsight;`),
`crates/overlord/src/memory/mod.rs`, `crates/overlord/src/memory/query.rs`

**Produces:** in `mod.rs`: `enum Backend { Off, Local, Hindsight }` and `backend_of(db: &Db, key: &str) ->
Result<Backend, Error>` (`stored_choice(db, key, MEMORY_BACKEND, MEMORY_BACKENDS, MEMORY_BACKEND_DEFAULT)`; the one
reader of the setting). In `query.rs`:

- `match_expr(&str) -> Option<String>`: tokens are maximal runs of Unicode alphanumerics, lowercased, deduplicated,
  those of at least 3 chars, the first 32 kept; each is a quoted FTS5 string, with a prefix `*` when at least 4 chars,
  joined by ` OR `; `None` with no token. (A dispatch query is a ticket title plus 500 chars of body: without the
  length floor, a 1-char prefix matches every row. A token holds no `"`, so nothing needs escaping.)
- `rrf(lexical: &[i64], vector: &[i64]) -> Vec<(i64, f64)>`: `Σ 1/(60 + rank)`, rank from 1, sorted by score descending,
  ties by id ascending.
- `encode(&[f32]) -> Vec<u8>` / `decode(&[u8]) -> Option<Vec<f32>>` (little-endian; `None` unless the length is a
  multiple of 4), `normalize` (unit length; a zero vector stays zero), `dot`.
- Constants: `FTS_LIMIT = 50`, `VECTOR_LIMIT = 50`, `RERANK_TOP = 20`, `MIN_COSINE` (vector-only hits below it are
  dropped, Task 7; calibrated in Task 9), `CHUNK_CHARS = 1200`, `SESSION_DOCS_MAX = 20_000` per workspace.

- [ ] Tests: tokenization (punctuation dropped, short tokens dropped, accents kept, duplicates collapsed, the 32 cap,
      empty query → `None`); RRF with two overlapping ranked lists and the tie order; blob round trip and a
      malformed blob.

### Task 5: `memory::corpus` and `memory::store`

**Files:** `crates/overlord/src/memory/corpus.rs`, `crates/overlord/src/memory/store.rs`,
`crates/overlord/src/session_files/entry.rs`, `crates/overlord/src/api/transcript.rs`

**Produces:** `enum Source { Subject, Note, Pin, Session, Retain }` (`as_str` = the CHECK values);
`Doc { source, reference, text, tags: Vec<String>, ts }`; `chunks(&str, max) -> Vec<String>` (paragraph boundaries,
a hard cut at `max` chars); `record_docs(db, key) -> Vec<Doc>`; `session_docs(session, path, consumed) -> (Vec<Doc>, u64)` (the
new consumed offset); and in `store.rs` `sync`, `retain`, `pending`, `set_embedding`, `lexical`, `vectors`, `counts`.

`record_docs` reads, for workspace `key`:
- **subjects** (`subjects`: `slug, title, body, created_ts, closed_ts`; open and closed): one doc per chunk of
  `[slug] title\n` + body, each chunk carrying that prefix; `ref = "<slug>#<n>"`; `ts = COALESCE(closed_ts, created_ts)`;
  tags `kind:subject-outcome`/`subject:<slug>`, the vocabulary `hindsight::hooks::outcome_item` already uses (a closed
  ticket also gets the line `closed <iso date>`).
- **notes** (`subject_notes`: `id, slug, agent, text, ts`): `[slug] note by <agent>: text`, `ref = "<id>"`.
- **pins** (`pins`: the Keep in mind list is `kind = 'note' AND source IS NULL`; `kind` is `'note'|'doc'`, added by
  migration 8, `source` marks a workspace job's own pin): every such pin, **done ones included** (a done pin keeps its
  row: `pins.rs` module doc), `text` (≤ 500 chars) + its `until` line, `ref = pins.id`, `ts = created_ts`. A decision
  noted in Keep in mind must outlive the moment its condition ends. `kind='doc'` pins are not indexed.

`session_docs`, only when `memory.sessions` is `on`: which files — the workspace's `sessions` rows
(`sessions.session_file`, column renamed from `omp_session` by migration 26; `store::sessions::session_file_of`),
retired or gone ones too, existing files only. A file that a `/clear` or `fresh_for_ticket` replaced is no longer named
by any row and is not indexed: stated limit. Mapping a file to a workspace through `header_cwd` /
`subjects.worktree` is rejected (a heuristic that can pull another workspace's transcript in). How: read
`session_files::cursor::read_session(path, Some(&Cursor { offset: consumed, ..Cursor::default() }))` in a loop until
it returns no entries (each call stops at `MAX_READ`, 4 MiB; a `Some` cursor at offset 0 reads from the start, where
`None` would start at the last 1 MiB), advance `consumed` to each `next.offset`; a file smaller than `consumed` was
rewritten: drop its docs and start at 0. Entries are `type == "message"`; `entry::fields(&e)` is the message, `role` is
`user` or `assistant`, the text is its `text` blocks (or the plain-string `content`). That helper does not exist in
`entry.rs`: `api/transcript.rs:285` has a private `texts(content)`; move it to `session_files::entry` as a `pub` function
and make `transcript.rs` call it (one definition). Docs of at least 80 chars, `ref = "<session name>/<entry id>#<n>"`
(entries without an `id` skipped; line numbers are not stored), `ts = entry_ts`. Tool calls and results are never
read. Per workspace at most `SESSION_DOCS_MAX` (oldest dropped). Turning `memory.sessions` off deletes the workspace's
`session` rows and its `memory_files` rows at the next index; on again re-reads from 0. Transcripts can hold pasted
secrets: they stay in the db, and with `memory.embedder = api` they, like every doc, are sent to Mimic.

`store` (all `&Db`, short, each write in one `db.tx`):
- `sync(db, key, sources: &[Source], docs) -> SyncReport`: for the given sources only, insert new `(source, ref)`,
  update changed text (clearing `embedding` and `embedding_model` in the same statement), update changed `tags`/`ts`
  without clearing, delete rows no doc names. Never called with `Source::Retain`; session docs are added by
  `add_session_docs` (insert-or-ignore + the cap + the `memory_files` row).
- `retain(db, key, document_id, docs)`: replaces the chunks of one document id: refuse a `document_id` containing `#`
  (`Error::refused`); delete the `retain` rows whose `substr(ref, 1, len) = "<document_id>#"`, insert
  `"<document_id>#<n>"`; no id given → `sha256(text)[..16 hex]` (`sha2` is a dependency), so re-retaining the same text
  is idempotent. `context` (verb option) is prepended to the text as its first line so it is searchable.
- `pending(db, key, model, limit) -> Vec<(id, text)>`: rows with `embedding IS NULL OR embedding_model != model`.
- `set_embedding(db, id, text_read, model, &[f32])`: `UPDATE … WHERE id = ? AND text = ?` (a concurrent `sync` that
  changed the text between the read and the write must not get a stale vector); returns whether it applied.
- `lexical(db, key, expr, tags, limit) -> Vec<(id, f64)>`: `memory_fts MATCH ?` joined to `memory_docs d ON d.id =
  memory_fts.rowid AND d.workspace = ?`, `ORDER BY bm25(memory_fts)`; the score returned is `-bm25` (higher is better).
  bm25's idf is table-wide, across workspaces; only the result set is per workspace.
- `vectors(db, key, model, tags) -> Vec<(id, Vec<f32>)>`: only rows whose `embedding_model == model` and whose blob
  length is `4 × dims`; cosine = `dot` of unit vectors, top `VECTOR_LIMIT`.
- `tags` filter (`--tag`): any-match, `EXISTS (SELECT 1 FROM json_each(d.tags) WHERE value IN (…))`, as Hindsight's
  `tags_match: "any"` (`hindsight/bank.rs:186`).
- `counts(db, key)`: docs per source, embedded, pending, files.

- [ ] Tests: `sync` inserts/updates/deletes and clears a stale embedding but not on a tags-only change, leaves `retain`
      and `session` rows alone; `set_embedding` refuses a stale text; `retain` replaces a document id's chunks and not a
      neighbour's (`a` vs `a#1` refused); `lexical` ranks by bm25 within the workspace only and honours `tags`;
      `vectors` skips another model's and wrong-length blobs; `record_docs` over a seeded db (a done pin kept, a
      `kind='doc'` pin and a job pin skipped); `session_docs` over a temp jsonl (user/assistant only, ≥ 80 chars,
      plain-string content, appended lines read from `consumed`, a shrunk file restarts).

### Task 6: embedders

**Files:** `crates/overlord/src/memory/embed.rs`, `crates/overlord/src/memory/local_model.rs`

**Produces:** `trait Embedder: Send + Sync + Debug { fn model(&self) -> &str; fn dims(&self) -> usize; fn
embed(&self, texts: Vec<String>, query: bool) -> BoxFuture<'_, Vec<Vec<f32>>> }`, `trait Reranker: Send + Sync + Debug {
fn rerank(&self, query: String, docs: Vec<String>) -> BoxFuture<'_, Vec<f32>> }` (scores in `docs` order);
`enum Mode { Query, Index }`; `struct Seams { embedder: Option<Arc<dyn Embedder>>, reranker: Option<Arc<dyn Reranker>> }`;
`seams_for(env, db: &Mutex<Db>, key, mode) -> Seams` reading `memory.embedder` and `memory.rerank` (`embedder_for` /
`reranker_for` are its two halves).

- `model()` strings are what `memory_docs.embedding_model` stores and what `pending`/`vectors` compare: `local:bge-small-en-v1.5`,
  `api:<API_EMBED_MODEL>:384`. Changing `memory.embedder` therefore re-embeds the workspace and never mixes vector
  spaces. `query == true` prepends BGE's retrieval instruction
  (`Represent this sentence for searching relevant passages: `) for the local model; documents get no prefix.
- `LocalEmbedder` / `LocalReranker`: one process-wide `OnceLock<Mutex<TextEmbedding>>` / `Mutex<TextRerank>` (fastembed's
  `embed` and `rerank` take `&mut self`). Options: `TextInitOptions::new(model).with_cache_dir(cache_dir(env))
  .with_show_download_progress(false).with_intra_threads(2)` (the daemon shares the host) and the pub field
  `auto_device = Some(fastembed::AutoDevicePolicy::PreferCPU)`: ort's default policy registers CoreML on macOS
  (fastembed `init.rs:40-45`), and the option structs are `#[non_exhaustive]`, so assign fields after `new()`.
  `cache_dir(env)` is `$HF_HOME` when set and non-empty (**fastembed lets `HF_HOME` win over `with_cache_dir`**,
  `common.rs:369`; `HF_ENDPOINT` and `HF_TOKEN` are read there too), else `<overlord root>/models`. Batches of at most 16
  texts, so the model lock is released between batches (a query waits at most one batch behind an indexing job).
  `try_new` downloads whatever is missing and has no offline switch, so `Mode::Query` is gated by a marker:
  `Mode::Index` writes `<cache_dir>/.overlord-memory/<model id>.ready` after a successful load and `Mode::Query`
  returns `None` without it; `Mode::Index` downloads under a process-wide lock. A deadline bounds the await, not the
  blocking thread: a timed-out call's result is dropped. Linux: `ort_library(env) -> Option<PathBuf>` (the path rule
  above, a pure function that is unit-tested with temp dirs) and the memoized `init_from`; a failed init is the
  `Status` reason ("ONNX Runtime not found at …"). Weights are English-only; French text still matches lexically.
- `ApiEmbedder`: Mimic's `POST {mimic.url}/v1/embeddings` with `Authorization: Bearer <key>` (`crate::mimic::config::load`;
  `MimicError::NotConfigured` → `None`), OpenAI shape `{model, input: [..], dimensions: 384}` → `data[].embedding`,
  through a transport seam like `watcher::call::Transport`; a wrong dimension refused, a 404/405 → unavailable with the
  reason. **Unverified assumption:** nothing in this repo calls `/v1/embeddings`, and the Mimic gateway's routes
  (`mimic` checkout, `crates/mimic/src/app.rs:1205-1209`) are `/v1/models`, `/v1/chat/completions`, `/v1/responses`,
  `/v1/messages`, `/v1/messages/count_tokens`: **no `/v1/embeddings`** on any branch checked. `API_EMBED_MODEL` is a
  constant (`text-embedding-3-small`, which accepts `dimensions`) to confirm with whoever owns Mimic; until the route
  exists `api` degrades to lexical with that reason, and the choice stays in `memory.embedder` as specified.

- [ ] Tests: the API request body and its parse (a fake transport), a wrong dimension refused, a 404 → unavailable,
      no Mimic → `None`; `ort_library` precedence (`ORT_DYLIB_PATH` set and existing, set but missing, install dir,
      none); `Mode::Query` with an empty cache → `None` without touching the network; `model()` strings.

### Task 7: retrieval and indexing

**Files:** `crates/overlord/src/memory/recall.rs`, `crates/overlord/src/memory/index.rs`,
`crates/overlord/src/memory/handlers.rs`

**Produces:** `search(db: &Mutex<Db>, key, query, seams: &Seams, deadline: Duration, limit) -> Search { hits: Vec<Hit>,
vector: Status, rerank: Status }`, `enum Status { Used, Unavailable(String), TimedOut }`, `Hit { id, source, reference,
text, tags, ts, lexical: Option<(usize, f64)>, vector: Option<(usize, f32)>, rrf: f64, rerank: Option<f32> }`;
`recall_rows(&[Hit], max_chars) -> Vec<Map<String, Value>>`; `explain(&Search) -> Value`;
`index(db: &Mutex<Db>, key, env, seams, budget) -> Report`; `sync_records(db: &Db, key) -> SyncReport`; job `memory.index` (`{key}`),
registered by `memory::handlers::memory_handlers()` like `hindsight::handlers::hindsight_handlers`.

`search`: (1) lock → `sync_records` (DB only, milliseconds; so a ticket opened a minute ago is findable before any
embedding) → `lexical` top `FTS_LIMIT` → unlock; (2) with an embedder, `timeout(remaining, embed(query, true))`, then
lock → `vectors` → cosine top `VECTOR_LIMIT`; (3) `rrf`; (4) with a reranker, the top `RERANK_TOP` fused hits are reranked
under the remaining time and reordered by score; (5) `limit`. Vector-only hits below `MIN_COSINE` are dropped, because
RRF has no absolute scale and without a floor the dispatch block would carry 8 unrelated facts every time (calibrated
in Task 9). Every deadline expiry or unavailable seam keeps what is already computed and records the `Status`.
`lexical.1` is `-bm25`.
`recall_rows` yields maps with the keys `recall_fields` prints (`hindsight/bank.rs:241`): `text`, `type` (= the source
name), `tags`, `occurred_start` (`overlord_core::state::iso(ts)`), `document_id` (the ref); `max_chars` is the verb's
`maxTokens × 4`, applied cumulatively (always at least one hit).

`index`: `sync_records`, then session docs when `memory.sessions` is on (in `spawn_blocking`) or the purge when it is
off; then, while `pending` is non-empty and the budget lasts, embed batches and `set_embedding` (lock only around
reads and writes). It returns counts and the `Status`; **an unavailable embedder is `Ok`** (the job must not fail and
be retried five times into `jobs_dead`, `jobs/queue.rs` `MAX_DELIVERIES`). The handler re-reads the backend and does
nothing unless it is `Local` (a job queued before a switch, or enqueued by hand with `overlord job enqueue`), so `off`
writes no rows; with `Mode::Index` it also prefetches the reranker when `memory.rerank` is on.

- [ ] Tests: no embedder → lexical only with status `unavailable`; a fake embedder that finds a paraphrase lexical
      misses; a deadline past → lexical only with `TimedOut`; rerank reorders; the `MIN_COSINE` floor; `limit`;
      `recall_rows`' keys and cumulative cap; index embeds pending docs and re-embeds on a model change; a stale text
      is not overwritten; a failing embedder is `Ok` with a status; the handler with the backend `hindsight`/`off`
      writes nothing; `memory_handlers()` is `["memory.index"]`.

### Task 8: routing — verbs, hooks, close, job

**Files:** `crates/overlord/src/swarm/hooks.rs`, `crates/overlord/src/swarm/mod.rs`,
`crates/overlord/src/swarm/dispatch.rs`, `crates/overlord/src/swarm/sessions_life.rs`,
`crates/overlord/src/swarm/tickets.rs`, `crates/overlord/src/memory/hooks.rs`,
`crates/overlord/src/hindsight/hooks.rs`, `crates/overlord/src/daemon/mod.rs`, `crates/overlord/src/daemon/compose.rs`,
`crates/overlord/src/jobs/actions.rs`, `crates/overlord/src/jobs/handlers.rs`, `crates/overlord/src/jobs/queue.rs`,
`crates/overlord/src/cli/memory.rs`, `crates/overlord/src/cli/tree.rs`, `crates/overlord/src/cli/access.rs`,
`crates/overlord/templates/worker.md`

- [ ] **The `Hooks` seam gets the db.** The trait has no db (`swarm/hooks.rs`: `context_block(&self, key, query)`,
      `on_create(&self, key)`, `hooks_enabled(&self, key)`), and a test db is in-memory (`Db::path()` is `:memory:`),
      so a hook cannot open its own. Change to `context_block(&self, db: &Mutex<Db>, key, query)` and `on_create(&self,
      db: &Mutex<Db>, key)`; `hooks_enabled` is unchanged. Callers: `swarm/dispatch.rs:445-446`
      (`s.hooks.context_block(&s.db, key, …)`) and `swarm/sessions_life.rs:271` (`s.hooks.on_create(&s.db, key)`).
      `HindsightHooks` ignores the db. Test impls to follow: `FailingContext` (`tests/lifecycle_cli.rs:875`) and
      `Rival` (`tests/lifecycle_cli.rs:1246`); `OnHooks` (`tests/jobs.rs:51`) and `NoHooks` do not change. Reword the
      module docs of `swarm/hooks.rs`, the `swarm/mod.rs:86` field doc and `daemon/compose.rs:29-30`.
- [ ] `MemoryHooks` (`memory/hooks.rs`) replaces `HindsightHooks` as the swarm's hooks: built by `MemoryHooks::of(env)`
      in `Swarm::of` (`swarm/mod.rs:126`, currently `HindsightHooks::of(env)?`) and in `daemon/mod.rs:421`
      (`let hooks: Arc<dyn Hooks> = Arc::new(HindsightHooks::of(&env)?)`, shared by every swarm `open_swarm` builds).
      It holds a `HindsightHooks` and a seam factory (`seams_for` by default; tests inject fakes). Per call it reads
      `backend_of(db, key)`: `Hindsight` → the delegate unchanged; `Local` → the local context block; `Off` →
      `Ok(String::new())`; `/test/…` and `OVERLORD_HINDSIGHT=off` → empty whatever the backend. Local block: `search`
      under the 10 s deadline with `Mode::Query` (query = the dispatch's `"{title}\n{body[..500]}"`), the first
      `CONTEXT_FACTS` hits as `- {text}` (each cut to 600 chars) under a heading that does not say Hindsight (e.g. `##
      Workspace memory (recalled for this subject; may be stale)`), then `More: \`memory_recall\` (\`query\`).` instead
      of the `hindsight` MCP tools line (`hindsight/hooks.rs:90-91`); empty when no hit. Failures are `tracing::info!`
      and an empty block. `on_create`: `Hindsight` → `ensure_bank` as today; `Local` → `queue_index`; `Off` → nothing.
- [ ] **Close routing.** `RetainOutcome` (`hindsight/hooks.rs:143`) becomes the memory close hook (move it to
      `memory/hooks.rs`; `swarm/tickets.rs:37` names it): it reads `backend_of(&swarm.db, key)` and routes —
      `Hindsight`: `queue_retain` of `outcome_item` as today; `Local`: `queue_index`; `Off`: nothing. `CloseHook::name`
      changes from `"hindsight retain"` to `"memory retain"` (pinned by `tests/tickets.rs:526`). `queue_retain`
      (`jobs/queue.rs:82`) hard-codes `hindsight.retain` and gates on `hooks.hooks_enabled`; add beside it
      `queue_index(db, hooks, key, now) -> Option<String>`: same gate, payload `{"key": key}`, skipped when an
      unclaimed `memory.index` job for that key already exists (`claimed_by IS NULL`, same payload), never fails
      (logs `memory: skipped index: queue unreachable: …`).
- [ ] **Job registry.** Add `"memory.index"` to `JOB_ACTIONS` (`jobs/actions.rs`; the array length 5 → 6, and
      `JobTables::compose` refuses a registry out of step with it), `memory_handlers()` to `jobs/handlers.rs::tables()`.
      `cli/tree.rs:21` lists the actions for `job enqueue --type`; cron validation (`cron/index.rs:34,77,194`) reads
      the same array.
- [ ] **Verbs.** `memory init|retain|recall` route by `backend_of(ctx.db, key)`; `keyed` in `cli/memory.rs` currently
      drops `ctx.db` and builds a `Bank` — read the backend first, drop the db only on the Hindsight path
      (`ctx.take_db()` and a `Mutex` on the local one, since `search`/`index` take `&Mutex<Db>`). Verbs run on
      overlordd, so the process-wide models are the daemon's (`client.rs`: every non-`Local` verb is `POST /api/verb`).
      `Off`: refused (`Error::refused("memory is off for <key>: overlord config set --id memory.backend --value local")`).
      Local `retain` takes `items_from`'s items (`content`, `document_id`, `context`, `tags`, `--wait` = embed before
      returning, else `queue_index`), prints `{"stored": n, "document_ids": [..]}`. Local `recall`: `search` with
      `Mode::Query`, the 120 s `VERB_TIMEOUT` as deadline, `recall_rows`, `--tag` any-match, `maxTokens × 4` chars.
      Local `init` (access `User`): `sync_records` + `index` with `Mode::Index`, prints
      `{"backend": "local", "docs": …, "embedded": …, "pending": …, "files": …, "vector": status, "rerank": status}`.
      New leaf `memory search` (local only; refused on the other two): `--query` (required), `--limit` (default 8),
      prints `explain` (per hit: source, ref, lexical/vector rank and score, rrf, rerank, a text excerpt; plus both
      `Status`es). It is a CLI verb only: not added to `cli/tools.rs` `TABLE` (the MCP tools stay `memory_recall`,
      `memory_retain`).
- [ ] **Verb tree and access.** `cli/tree.rs:533` group help `hindsight: the workspace's memory bank` and the three
      leaves' texts ("bank", "extraction") reworded backend-neutral; add the `search` leaf. `cli/access.rs`: `"memory
      search"` → `Access::Any` (a leaf missing from `access_of` fails the registry's build, `cli/mod.rs:880`: "verbs
      with no access class"); `memory::register` sets its handler (`registry.set("memory search", …)`, else the build
      fails with "verbs with no code"). `client_inputs` is unchanged (`memory retain` still
      reads `file`). No HTTP route changes: `openapi.json` has no `memory` path (verbs travel through the generic
      `POST /api/verb` and `/api/mcp`), so `just openapi` is not needed.
- [ ] **Brief text.** `templates/worker.md:182` (`rule id="memory"`): "The workspace remembers across tickets
      (Hindsight)" → backend-neutral. It is part of the brief every session reads: the change shows up as a rule diff
      (`swarm/brief_notice.rs`), which is intended; a rule's change bumps nothing else.
- [ ] **Tests that pin today's behaviour** (all of them assume Hindsight, and the default is now `local`):
      - `tests/hindsight.rs` `mod verbs` (`recall_prints…`, `init_prints…`, `a_server_failure…`,
        `a_missing_mcp_json…`) and `mod hooks` (`queue_the_closed_outcome…`, `lose_the_fact…`, the
        `HindsightHooks::of` cases, `swallow_a_failed_ensure_bank…`): store `memory.backend=hindsight` for
        `/perso/workspace` first (`store::stored::store_value` after `init_workspace`; the settings FK needs the row) or
        go through `HindsightHooks` directly. `mod hooks::queue_the_closed_outcome…` uses `Swarm::of`, whose hooks are
        now `MemoryHooks`, and `RetainOutcome` at its new path.
      - `tests/tickets.rs:526` (hook name list → `"memory retain"`); `tests/lifecycle_cli.rs` `FailingContext`/`Rival`
        (trait signature); `tests/jobs.rs:726-777` and `:738` (declared actions now include `memory.index`),
        `tests/cron.rs:250,551` (the "one of …" text), `tests/daemon_loops.rs:725` (kinds list, add `memory.index`),
        `tests/jobs.rs:633` (`queue_retain` unchanged) plus a `queue_index` case.
      - Goldens: `crates/overlord/tests/fixtures/goldens/help/{overlord,overlord__memory,overlord__memory__init,
        overlord__memory__retain,overlord__memory__recall,overlord__job__enqueue}/stdout` rewritten with
        `OVERLORD_GOLDEN_BLESS=1` (it rewrites only existing golden dirs: create `overlord__memory__search/` with
        `result.json` (`argv: ["memory","search","-h"]`), `stdout`, `stderr` first, copying `overlord__memory__recall`'s
        layout); `tests/fixtures/mcp_tools.golden.json` (`memory_recall`, `memory_retain` descriptions) with
        `UPDATE_GOLDEN=1 cargo test -p overlord --lib cli::tools`; `tests/fixtures/goldens/render/brief.json`
        (`OVERLORD_GOLDEN_BLESS=1`, `swarm::brief::tests::render_brief_matches_its_golden`). Review each diff.
      - New: `MemoryHooks` per backend (hindsight delegates, local block with a fake `Seams`, off empty, `/test/` empty,
        never `Err`); `RetainOutcome` per backend; the verbs per backend through `registry.run`; `memory search` output;
        `queue_index` dedupe.

### Task 9: verification on this host

- [ ] `just check`, `just test` (the 92 % floor and the wall budget hold; `cargo build --locked` works after Task 1).
- [ ] `cargo tree -p overlord -i native-tls` is empty; `docker build` of the Linux image reaches the final stage and
      `/opt/overlord/lib/libonnxruntime.so` exists; no unit test touched the network or ORT.
- [ ] A real-workspace run with the model downloaded: `overlord memory init`, then `memory search` comparing lexical-only
      (`memory.embedder off`) and hybrid on a paraphrase; calibrate `MIN_COSINE`; check a dispatch's context block; the
      three backends through the verbs (`off` refuses, `hindsight` as before).
- [ ] Measure and write down: reranker latency and both model sizes against the brief's figures, daemon RSS with both
      models loaded, one `search` over a 5 k-doc workspace.
- [ ] Ask the Mimic owner whether `/v1/embeddings` exists and which model id it takes; set `API_EMBED_MODEL` accordingly
      or record that `api` stays lexical until it does.

## Decisions taken while hardening

Judgement calls made without asking, each reversible in its task: models under `<overlord root>/models` (backup copies
the agent dir); the `Hooks` trait takes the db; the query path never downloads; pins include done ones; sessions =
the files `sessions.session_file` names, read incrementally from `memory_files.size`; `retain` rows are primary data;
`memory search` is a CLI verb, `Access::Any`, not an MCP tool; the `MIN_COSINE` floor; `api` degrades to lexical
because Mimic's `/v1/embeddings` is unverified; existing workspaces switch to `local` on upgrade.

## As built (where the code departs from the tasks above)

- Hooks keep their db-less interface: `memory::hooks::MemoryHooks` opens the state dir's db per call
  (`memory::index::open_db`); the close hook (`memory::hooks::RetainOutcome`, name `memory retain`) uses the swarm's.
- Futures stay `Send` by owning the db (`recall::search(db: Db, …)`, `index::index(db: Db, …)`) or borrowing it `&mut`
  (`embed_pending`), not through `&Mutex<Db>`; no `Mode`/`Seams` types: `embed::embedder_for` and `reranker_for` give
  `Result<Arc<dyn …>, String>`, the `Err` being the reason shown as `skipped: …`.
- The download gate is per call: a query embedding or a rerank loads a model only once an index pass wrote its
  `.ready-<model>` marker under `<overlord root>/models`; an index pass may download (`Reranker::prepare`).
- `local_model::availability` refuses under `OVERLORD_UNDER_TEST`, so no test loads a model.
- Session transcripts come from `sessions.session_file` and are re-read whole when their size or mtime changed
  (`memory_files` keeps both); no cursor.
- Tuned on this host's workspace: `CHUNK_CHARS = 500` (1200 blurred BGE-small's vectors), hits collapsed to one per
  record, and the rerank fused as a third RRF ranking instead of re-sorting (Jina turbo's near-tied scores demoted the
  hit BM25 and the vectors both ranked first). `MIN_COSINE = 0.5` only drops unrelated text: BGE-small scores relevant
  chunks 0.59-0.74 and unrelated ones up to 0.61 here, so no cosine floor separates them.
- A dispatch's block is therefore filtered by agreement, not by a score (`recall::dispatch_facts`): a hit must sit in
  the top `AGREE_RANK = 10` of both rankings, and the dispatched ticket's own brief is left out. Measured over this
  workspace's ten tickets with transcripts off: 0 to 3 facts each, none for an unrelated brief. With transcripts on an
  unrelated brief still drew 2 transcript chunks.
- A dispatch queues no index pass; a closed ticket, `memory retain` and `memory init` do.
- After review: a gated model call never waits on the model's lock (`try_lock`), `store::sync` matches its prefix
  exactly and leaves unchanged rows unwritten, a retained text without an id is keyed by its content's hash, an item
  without `content` and a document id holding `#` are refused, a transcript's recalled-facts block is not indexed, and
  at the transcript cap an indexed transcript still follows its file.
- #1028 removed the schema golden and the help and brief goldens: Task 3's `DEVIATIONS` rows and the golden steps of
  Task 8 no longer apply.
- The API embedder asks Mimic for `memory.api-model` (default `potion-base-8M`, the model Mimic bundles) and takes
  vectors of any one length: Mimic's route (ticket `mimic-embeddings-route`) serves its own model, not 384 dimensions.
