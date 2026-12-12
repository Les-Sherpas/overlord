# Memory page: search, source filter, delete

The web app's Memory page (rail → Memory, `/memory`) shows what the workspace's local memory index (`memory_docs`) holds.

- **List**: without a search, rows are listed newest first, with the total the filter matches and the index's size.
- **Search**: the text goes through the recall `overlord memory search` runs (`memory::recall::search`: BM25 and
  meaning fused by RRF, then the optional cross-encoder). Each hit shows its rank, its keyword rank and BM25, its
  meaning rank and cosine, the rerank score and the fused score. A skipped stage says why (`rerank skipped: …`).
- **Filter**: sources (tickets, notes, pins, sessions, retained) and a time range (24 hours, 7 days, 30 days). On a
  search the filter applies after the ranking, so a hit keeps the scores `memory search` gives it.
- **Row**: source, the ticket it belongs to (a link to the ticket's panel on Tasks), its reference, its age, the text
  cut at 280 characters with Show all, and for a search hit its scores.
- **Delete**: retained rows only (`memory retain`), after a confirmation; the row and its full-text entry go
  (the `memory_fts_ad` trigger). Rows indexed from a ticket, note, pin or session transcript are refused (409 with the
  reason) and carry no Delete button: the next index pass (`sync_records`, `sync_corpus`) would write them again from
  their record. They leave memory when their record does.
- **Backend not local**: with `memory.backend` off or hindsight the page says why it has nothing to list, with a link to
  the setting, instead of an empty list.

_Screenshots for this report stay in the repository's private archive._
