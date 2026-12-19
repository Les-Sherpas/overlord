import type { ArtifactView } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { ARTIFACT_KINDS, entryOf, isArtifactKind, prRef, prUrl, ticketOf } from "./entries";

const VIEW: ArtifactView = {
  createdTs: 1_800_000_000,
  endedTs: null,
  file: "/s/art-1/a.md",
  files: ["/s/art-1/a.md"],
  id: "art-1",
  kind: "report",
  pr: { number: 412, repo: "acme/app" },
  project: "auth",
  session: null,
  slug: "sign-in",
  state: "open",
  ticketTitle: "Sign-in rework",
  title: "Report",
  updatedTs: 1_800_000_000,
};

describe("an artifact as the list reads it", () => {
  it("keeps what the page shows and drops the rest of the view", () => {
    const entry = entryOf(VIEW);
    expect(entry).toMatchObject({ files: ["/s/art-1/a.md"], kind: "report", session: null });
    expect(entry).not.toHaveProperty("file");
    expect(entry).not.toHaveProperty("endedTs");
  });

  it("reads an absent ticket, project or session as null", () => {
    const { slug: _slug, ticketTitle: _title, project: _project, ...bare } = VIEW;
    expect(entryOf(bare)).toMatchObject({ project: null, slug: null, ticketTitle: null });
  });

  it("names the ticket by its title, else its slug, else nothing", () => {
    expect(ticketOf(entryOf(VIEW))).toBe("Sign-in rework");
    expect(ticketOf(entryOf({ ...VIEW, ticketTitle: null }))).toBe("sign-in");
    expect(ticketOf(entryOf({ ...VIEW, slug: null, ticketTitle: null }))).toBe("");
  });

  it("names a report's pull request and links it on GitHub", () => {
    expect(prRef({ number: 412, repo: "acme/app" })).toBe("acme/app#412");
    expect(prUrl({ number: 412, repo: "acme/app" })).toBe("https://github.com/acme/app/pull/412");
  });

  it("knows the kinds a filter value may name", () => {
    expect(ARTIFACT_KINDS.every(isArtifactKind)).toBe(true);
    expect(isArtifactKind("pin")).toBe(false);
  });
});
