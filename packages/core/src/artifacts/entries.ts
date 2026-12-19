/**
 * The Artifacts page's rows: every document a session produced (`GET /api/artifacts`), newest first. One store holds
 * them all whatever their kind, under one id space (`art-…`), so `?artifact=<id>` opens any of them in the dock.
 */

import type { ArtifactView } from "@overlord/api/client/types.gen";

/**
 * What an artifact is, which decides how the dock draws it: `report` a Markdown report, research or plan merged from a
 * repository's `docs/{reports,research,plans}/`; `doc` any other Markdown a session published (a design doc, release
 * notes, a write-up); `lavish` a live HTML artifact in its sandbox; `diagram` one SVG or Mermaid file; `images` one or
 * more pictures (screenshots, mockups).
 */
export type ArtifactKind = "report" | "doc" | "lavish" | "diagram" | "images";

/** The kinds in the order the Kind filter and grouping list them. */
export const ARTIFACT_KINDS: readonly ArtifactKind[] = [
  "report",
  "doc",
  "lavish",
  "diagram",
  "images",
];

/** A kind's word, one and many: "Report", "Reports". */
export const KIND_WORDS: Readonly<
  Record<ArtifactKind, { readonly one: string; readonly many: string }>
> = {
  diagram: { many: "Diagrams", one: "Diagram" },
  doc: { many: "Docs", one: "Doc" },
  images: { many: "Image sets", one: "Image set" },
  lavish: { many: "Lavish", one: "Lavish" },
  report: { many: "Reports", one: "Report" },
};

/** Whether `kind` names an artifact kind (a filter value read off a URL may not). */
export function isArtifactKind(kind: string): kind is ArtifactKind {
  return (ARTIFACT_KINDS as readonly string[]).includes(kind);
}

/** One artifact as the list reads it. */
export type ArtifactEntry = {
  readonly id: string;
  readonly kind: ArtifactKind;
  readonly title: string;
  /** The session that published it; null for one overlordd filed itself (a report merged from a pull request). */
  readonly session: string | null;
  /** The ticket it belongs to; null for the main session's own. */
  readonly slug: string | null;
  /** That ticket's title, kept once the ticket closes; null with no ticket. */
  readonly ticketTitle: string | null;
  /** That ticket's project key; null for none. */
  readonly project: string | null;
  /** A lavish artifact's life: open (its session still edits it), ended, archived. Every other kind is `open`. */
  readonly state: "open" | "ended" | "archived";
  /** Its files on the host, in reading order: the Markdown, the HTML, each picture. */
  readonly files: readonly string[];
  /** The pull request a merged report came from; null for anything else. */
  readonly pr: { readonly repo: string; readonly number: number } | null;
  readonly createdTs: number;
  readonly updatedTs: number;
};

/** `view`, as `GET /api/artifacts` sent it, as the list reads it. */
export function entryOf(view: ArtifactView): ArtifactEntry {
  return {
    createdTs: view.createdTs,
    files: view.files,
    id: view.id,
    kind: view.kind,
    pr: view.pr ?? null,
    project: view.project ?? null,
    session: view.session ?? null,
    slug: view.slug ?? null,
    state: view.state,
    ticketTitle: view.ticketTitle ?? null,
    title: view.title,
    updatedTs: view.updatedTs,
  };
}

/** The pull request a report came from, as GitHub names it: `owner/repo#12`. */
export function prRef(pr: NonNullable<ArtifactEntry["pr"]>): string {
  return `${pr.repo}#${pr.number}`;
}

/** The pull request's page on GitHub. */
export function prUrl(pr: NonNullable<ArtifactEntry["pr"]>): string {
  return `https://github.com/${pr.repo}/pull/${pr.number}`;
}

/** A row's ticket as the Ticket column and filter name it: its title, else its slug; "" for none. */
export function ticketOf(entry: ArtifactEntry): string {
  return entry.slug === null ? "" : (entry.ticketTitle ?? entry.slug);
}
