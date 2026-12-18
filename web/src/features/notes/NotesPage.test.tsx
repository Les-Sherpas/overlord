import type { PinView } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { NO_VOCAB } from "@overlord/api/vocab";
import { formatCited, type PendingCitation, withCited } from "@overlord/core/chat/cite";
import { queuedKeys } from "@overlord/core/notes/noteCitation";
import { resetNoteExpansion } from "@overlord/core/notes/noteExpansion";
import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type ReactNode, useEffect, useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CitedList } from "@/features/chat/CitedList";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { lastNotice } from "@/test/notices";
import { NoteRow } from "./NoteRow";
import { NotesPage } from "./NotesPage";

const PROJECT = "/test/workspace";

const [NOTE, , DOC] = fixture.status.pins;

/** The fixture with `pins` as its open pins. */
function withPins(pins: readonly unknown[]) {
  return { ...fixture, status: { ...fixture.status, pins } };
}

/** A row of the Notes page, by a text it shows. */
async function rowOf(text: string): Promise<HTMLElement> {
  const found = (await within(await notes()).findByText(text)).closest("li");
  if (found === null) {
    throw new Error(`${text} has no row`);
  }
  return found;
}

let snapshot: unknown = fixture;
let calls: Call[] = [];

beforeEach(() => {
  resetNoteExpansion();
  window.localStorage.clear();
  snapshot = fixture;
  calls = serve({
    "GET /api/artifacts": () => [
      {
        createdTs: 1_800_000_000,
        endedTs: null,
        file: "/w/.lavish/billing/index.html",
        id: "art-k3j9x2qd",
        session: "Ann",
        slug: "billing",
        state: "open",
        title: "Billing options",
        updatedTs: 1_800_000_000,
      },
    ],
    "GET /api/snapshot": () => snapshot,
    "POST /api/pins/:id/done": ({ params }) => ({
      ...fixture.status.pins.find((p) => p.id === params.id),
      done: "2027-01-15T09:00:00Z",
    }),
    "POST /api/pins/:id/undone": ({ params }) => ({
      ...fixture.status.pins.find((p) => p.id === params.id),
      done: null,
    }),
  });
});

/** What the dock's Artifacts tab shows, as `id in tab`, or `nothing`: the store read the way the dock does. */
function Opened() {
  const dock = useDock();
  return (
    <output data-testid="opened">
      {dock.state.artifact === null ? "nothing" : `${dock.state.artifact} in ${dock.active}`}
    </output>
  );
}

/**
 * The main session's chat as far as citing goes: it registers its cite channel with the dock the way `SessionChat`
 * does, lists what waits in its composer, and shows the message those citations make once sent.
 */
function MainChat() {
  const { registerCiteChannel, takeQueuedCites } = useDock();
  const [cited, setCited] = useState<readonly PendingCitation[]>([]);
  const [sent, setSent] = useState("");
  useEffect(() => {
    const unregister = registerCiteChannel("Lead", {
      cite: (c, key) => setCited((now) => withCited(now, c, key)),
      queued: new Set(queuedKeys(cited)),
    });
    for (const { citation, queueKey } of takeQueuedCites("Lead")) {
      setCited((now) => withCited(now, citation, queueKey));
    }
    return unregister;
  }, [registerCiteChannel, takeQueuedCites, cited]);
  return (
    <>
      <CitedList cited={cited} setCited={setCited} />
      <button onClick={() => setSent(formatCited(cited, "do it"))} type="button">
        Send
      </button>
      <output data-testid="sent">{sent}</output>
    </>
  );
}

/** The main session's chat, opened by a button: the page the user lands on after citing from another one. */
function ChatLater() {
  const [open, setOpen] = useState(false);
  return open ? (
    <MainChat />
  ) : (
    <button onClick={() => setOpen(true)} type="button">
      Open chat
    </button>
  );
}

/** The Notes page as its route draws it, once the snapshot is read. */
function NotesRoute() {
  const read = useQuery(snapshotQuery(PROJECT)).data;
  return read === undefined ? null : (
    <NotesPage
      hrefOf={() => "/"}
      now={Date.now()}
      open={() => {}}
      project={PROJECT}
      snapshot={read}
    />
  );
}

/** The Notes page, in a region named "Notes", on the page at `at`, with the main session Lead. */
function renderNotes(
  at = "/notes",
  {
    chat = false,
    chatLater = false,
  }: { readonly chat?: boolean; readonly chatLater?: boolean } = {},
) {
  return renderAt(
    () => (
      <DockProvider main="Lead" project={PROJECT}>
        <section aria-label="Notes">
          <NotesRoute />
        </section>
        <Opened />
        {chat ? <MainChat /> : null}
        {chatLater ? <ChatLater /> : null}
      </DockProvider>
    ),
    at,
  );
}

/** One note in a workspace with no main session, drawn alone inside the page its panel actions come from. */
function renderNoteWithoutMain(at: string) {
  return renderAt(
    () => (
      <DockProvider main={null} project={PROJECT}>
        <WorkspacePage hrefOf={() => "/"} open={() => {}} project={PROJECT} vocab={NO_VOCAB}>
          <section aria-label="Notes">
            <NoteRow now={Date.now()} pin={NOTE as PinView} />
          </section>
        </WorkspacePage>
      </DockProvider>
    ),
    at,
  );
}

function renderAt(component: () => ReactNode, at = "/") {
  const root = createRootRoute({ component });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: [at] }),
    routeTree: root,
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return router;
}

async function notes() {
  return screen.findByRole("region", { name: "Notes" });
}

describe("the Notes page", () => {
  it("lists the main session's notes and a job's with what ends them in words, and marks one done", async () => {
    renderNotes();
    const aside = await notes();
    await within(aside).findByRole("heading", { name: "Notes" });
    const note = await rowOf("Freeze deploys until Friday");
    expect(within(note).getByText("clears when task fix-login closes")).toBeTruthy();
    expect(within(aside).getByText("Upgrade to 1.2.0")).toBeTruthy();
    await userEvent.click(
      within(note).getByRole("button", { name: "Mark done: Freeze deploys until Friday" }),
    );
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        path: "/api/pins/H/done",
        query: { project: PROJECT },
      }),
    );
  });

  it("opens a CRITICAL note with the list and draws its body as sanitized Markdown: bullets, steps, code and links, a single newline a line break, its title and level on the head", async () => {
    const text = [
      "**Say go**",
      "first line",
      "second line",
      "",
      "- why: `cert` lapses",
      "- see [the PR](https://example.org/pull/1) and [bad](javascript:alert(1))",
      "",
      "1. sign in",
      "2. say go",
      "",
      "<script>window.hacked = true</script><img src=x onerror=alert(1)> ![pic](https://example.org/p.png)",
    ].join("\n");
    snapshot = withPins([{ ...NOTE, id: "MD", level: "CRITICAL", text, title: "Say go" }]);
    renderNotes();
    const aside = await notes();
    const body = await waitFor(() => {
      const found = aside.querySelector<HTMLElement>('[data-slot="note-text"]');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(
      within(aside).getByText("Say go", { selector: '[data-slot="note-title"]' }),
    ).toBeTruthy();
    expect(body.querySelector("strong")?.textContent).toBe("Say go");
    expect(body.querySelectorAll("ul > li")).toHaveLength(2);
    expect(body.querySelectorAll("ol > li")).toHaveLength(2);
    expect(body.querySelector("li code")?.textContent).toBe("cert");
    expect(body.querySelectorAll("p br")).toHaveLength(2);
    expect(within(body).getByRole("link", { name: "the PR" }).getAttribute("href")).toBe(
      "https://example.org/pull/1",
    );
    expect(body.querySelector('a[href^="javascript:"], script, img, [onerror]')).toBeNull();
    expect((window as unknown as { hacked?: boolean }).hacked).toBeUndefined();
    const badge = within(aside).getByText("critical");
    expect(body.contains(badge)).toBe(false);
  });

  it("keeps a title-only note a plain row with no chevron, and opens another's body, minus a long command and a long URL, from its title", async () => {
    const cmd = `./scripts/deploy.sh --env staging && ${"./scripts/deploy.sh --env production --region us-test-1 ".repeat(6)}`;
    const link = `https://example.org/${"very-long-segment/".repeat(20)}end?ref=${"x".repeat(80)}`;
    snapshot = withPins([
      {
        ...NOTE,
        cmd: null,
        id: "ONE",
        level: "NONE",
        links: [],
        text: "",
        title: "One line, as before.",
      },
      {
        ...NOTE,
        cmd,
        id: "LONG",
        level: "NONE",
        links: [link],
        text: "- needs you: say go",
        title: "Move the server",
      },
    ]);
    renderNotes();
    const old = await rowOf("One line, as before.");
    expect(old.querySelectorAll('[data-slot="note-text"]')).toHaveLength(0);
    const row = await rowOf("Move the server");
    expect(within(row).getByRole("button", { name: "Mark done: Move the server" })).toBeTruthy();
    await userEvent.click(within(row).getByRole("button", { name: "Expand note LONG" }));
    const chip = row.querySelector("code");
    expect(chip?.textContent).toBe(cmd);
    expect(chip?.className).toContain("[overflow-wrap:anywhere]");
    expect(chip?.className).toContain("whitespace-pre-wrap");
    const anchor = within(row).getByRole("link");
    expect(anchor.getAttribute("title")).toBe(link);
    expect(anchor.textContent).toContain("example.org/");
    expect(anchor.textContent).not.toContain("very-long-segment/very-long-segment/very");
    expect(anchor.className).toContain("max-w-full");
  });

  it("opens a note from its head, which says so with aria-expanded, and closes it again on the next press or the keyboard", async () => {
    snapshot = withPins([
      {
        ...NOTE,
        cmd: "just rotate",
        id: "EX",
        level: "NONE",
        links: ["https://example.org/runbook"],
        text: "- why: the cert lapses\n- after: sign-ins stop",
        title: "Rotate the certificate",
      },
    ]);
    renderNotes();
    const row = await rowOf("Rotate the certificate");
    const head = within(row).getByRole("button", { name: "Expand note EX" });
    expect(head.getAttribute("aria-expanded")).toBe("false");
    expect(row.querySelector('[data-slot="note-text"]')).toBeNull();
    expect(row.querySelector("code")).toBeNull();
    expect(within(row).queryByRole("link")).toBeNull();
    expect(within(row).getByText(/^clears when /u)).toBeTruthy();
    await userEvent.click(head);
    expect(head.getAttribute("aria-expanded")).toBe("true");
    expect(row.querySelector('[data-slot="note-text"]')?.textContent).toContain("why: the cert");
    expect(row.querySelector("code")?.textContent).toBe("just rotate");
    expect(within(row).getByRole("link").getAttribute("href")).toBe("https://example.org/runbook");
    head.focus();
    await userEvent.keyboard("{Enter}");
    expect(head.getAttribute("aria-expanded")).toBe("false");
    await waitFor(() => expect(row.querySelector('[data-slot="note-text"]')).toBeNull());
    await userEvent.keyboard("[Space]");
    expect(head.getAttribute("aria-expanded")).toBe("true");
  });

  it("holds a note's body, command and links inside its collapsible panel, and toggles only on the chevron, never on the title", async () => {
    snapshot = withPins([
      {
        ...NOTE,
        cmd: "just rotate",
        id: "PN",
        level: "NONE",
        text: "- why: the cert lapses",
        title: "Rotate the certificate",
      },
    ]);
    renderNotes();
    const row = await rowOf("Rotate the certificate");
    const chevron = within(row).getByRole("button", { name: "Expand note PN" });
    await userEvent.click(within(row).getByText("Rotate the certificate"));
    expect(chevron.getAttribute("aria-expanded")).toBe("false");
    expect(
      within(row)
        .getAllByRole("button")
        .some((b) => b.contains(row.querySelector('[data-slot="note-title"]'))),
    ).toBe(false);
    await userEvent.click(chevron);
    const panel = row.querySelector('[data-slot="collapsible-content"]');
    expect(panel?.querySelector('[data-slot="note-text"]')?.textContent).toContain("why: the cert");
    expect(panel?.querySelector("code")?.textContent).toBe("just rotate");
    expect(chevron.getAttribute("aria-controls")).toBe(panel?.id);
    await userEvent.click(within(row).getByText("Rotate the certificate"));
    expect(chevron.getAttribute("aria-expanded")).toBe("true");
  });

  it("says a note's title once: a body paragraph equal to the title is not drawn, and a body that was only that has nothing to open", async () => {
    snapshot = withPins([
      {
        ...NOTE,
        id: "T1",
        level: "CRITICAL",
        text: "Mac is offline.\n\nIt did not come back.",
        title: "Mac is offline",
      },
      { ...NOTE, id: "T2", level: "LOW", text: "Disk is full", title: "Disk is full" },
    ]);
    renderNotes();
    const row = await rowOf("Mac is offline");
    expect(row.querySelector('[data-slot="note-text"]')?.textContent).toBe("It did not come back.");
    expect(within(row).getAllByText("Mac is offline")).toHaveLength(1);
    const bare = await rowOf("Disk is full");
    expect(within(bare).queryByRole("button", { name: /^(Expand|Collapse) note/u })).toBeNull();
  });

  it("opens a CRITICAL note, or one just added, with the list and keeps a choice made by hand for the session", async () => {
    snapshot = withPins([
      {
        ...NOTE,
        created: "2027-01-15T08:00:01Z",
        id: "HI",
        level: "CRITICAL",
        text: "- urgent",
        title: "An urgent one",
      },
      {
        ...NOTE,
        created: "2027-01-15T08:00:02Z",
        id: "LO",
        level: "LOW",
        text: "- later",
        title: "A low one",
      },
    ]);
    renderNotes();
    const high = within(await rowOf("An urgent one")).getByRole("button", {
      name: "Collapse note HI",
    });
    expect(high.getAttribute("aria-expanded")).toBe("true");
    const low = within(await rowOf("A low one")).getByRole("button", { name: "Expand note LO" });
    expect(low.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(low);
    await userEvent.click(high);
    expect(low.getAttribute("aria-expanded")).toBe("true");
    expect(high.getAttribute("aria-expanded")).toBe("false");
  });

  it("cites a note into the main session's composer as a note cite block, once however many times it is pressed, and sends it with the next prompt", async () => {
    snapshot = withPins([
      {
        ...NOTE,
        cmd: "overlord upgrade",
        level: "HIGH",
        links: ["https://example.com/runbook"],
        text: "",
        title: "Freeze deploys until Friday",
      },
      DOC,
    ]);
    renderNotes("/", { chat: true });
    const note = await rowOf("Freeze deploys until Friday");
    const cite = within(note).getByRole("button", { name: "Cite H: Freeze deploys until Friday" });
    expect(cite.getAttribute("title")).toBe("Cite in the chat");
    await userEvent.dblClick(cite);
    const list = await screen.findByRole("list", { name: "Cited in the next message" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);
    expect(list.textContent).toContain("Note H");
    expect(list.textContent).toContain("Freeze deploys until Friday");
    const cited = within(note).getByRole("button", {
      name: "Cited H: Freeze deploys until Friday",
    });
    expect(cited.getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(cited);
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByTestId("sent").textContent).toBe(
      [
        "[cite · note H · HIGH] What follows is a note the user keeps in mind (its command, links and end condition are listed under the text); act on it as written.",
        "> Freeze deploys until Friday",
        ">",
        "> Command: overlord upgrade",
        "> Link: https://example.com/runbook",
        "> Clears when: ticket fix-login closes",
        "",
        "do it",
      ].join("\n"),
    );
  });

  it("brings the Cite button back once the citation is taken out of the composer", async () => {
    renderNotes("/", { chat: true });
    const note = await rowOf("Freeze deploys until Friday");
    await userEvent.click(within(note).getByRole("button", { name: /^Cite H: / }));
    await userEvent.click(
      await screen.findByRole("button", { name: "Remove the citation of Note H" }),
    );
    expect(
      within(note)
        .getByRole("button", { name: /^Cite H: / })
        .getAttribute("aria-pressed"),
    ).toBe("false");
    expect(screen.queryByRole("list", { name: "Cited in the next message" })).toBeNull();
  });

  it("never disables Cite: off the chat it keeps the citation, which the chat takes into its composer once open, and a document has none", async () => {
    snapshot = withPins([NOTE, DOC]);
    renderNotes("/", { chatLater: true });
    const note = await rowOf("Freeze deploys until Friday");
    const cite = within(note).getByRole("button", { name: /^Cite H: / });
    expect((cite as HTMLButtonElement).disabled).toBe(false);
    expect(cite.getAttribute("title")).toBe("Go to the chat and cite this note there");
    await userEvent.click(cite);
    await userEvent.click(screen.getByRole("button", { name: "Open chat" }));
    const list = await screen.findByRole("list", { name: "Cited in the next message" });
    expect(list.textContent).toContain("Note H");
    expect(
      within(note)
        .getByRole("button", { name: /^Cited H: / })
        .getAttribute("aria-pressed"),
    ).toBe("true");
    const doc = await rowOf("Merge queue review");
    expect(within(doc).queryByRole("button", { name: /^Cite/ })).toBeNull();
  });

  it("never disables Cite: with no main session yet it copies the note's ID and says there is none", async () => {
    const write = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: write },
    });
    const router = renderNoteWithoutMain("/sessions");
    const note = await rowOf("Freeze deploys until Friday");
    const cite = within(note).getByRole("button", { name: /^Cite H: / });
    expect((cite as HTMLButtonElement).disabled).toBe(false);
    expect(cite.getAttribute("title")).toBe(
      "There is no main session yet: copies the note's ID to cite once there is one",
    );
    await userEvent.click(cite);
    expect(write).toHaveBeenCalledWith("H");
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: "Note H's ID is copied: paste it in the main session's chat once there is one.",
        kind: "success",
        title: "There is no main session yet",
      }),
    );
    expect(router.state.location.pathname).toBe("/sessions");
  });

  it("says there is no main session yet even when the note's ID could not be copied", async () => {
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: () => Promise.reject(new Error("denied")) },
    });
    renderNoteWithoutMain("/");
    const note = await rowOf("Freeze deploys until Friday");
    await userEvent.click(within(note).getByRole("button", { name: /^Cite H: / }));
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: "Cite note H in the main session's chat once there is one.",
        kind: "error",
        title: "There is no main session yet",
      }),
    );
  });

  it("says so too when the page has no clipboard at all (not a secure context)", async () => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
    renderNoteWithoutMain("/");
    const note = await rowOf("Freeze deploys until Friday");
    await userEvent.click(within(note).getByRole("button", { name: /^Cite H: / }));
    await waitFor(() => expect(lastNotice()).toMatchObject({ kind: "error" }));
  });

  it("copies a note's ID from its chip and says so", async () => {
    const write = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: write },
    });
    renderNotes();
    const note = await rowOf("Freeze deploys until Friday");
    await userEvent.click(within(note).getByRole("button", { name: "Copy note ID H" }));
    expect(write).toHaveBeenCalledWith("H");
    expect(await within(note).findByRole("button", { name: "Copied H" })).toBeTruthy();
  });

  it("lists every note of a long list at once: the page scrolls, nothing hides behind Show more", async () => {
    snapshot = withPins(
      Array.from({ length: 12 }, (_, i) => ({
        ...NOTE,
        id: `M${i}`,
        text: "",
        title: `Note ${i}`,
      })),
    );
    renderNotes();
    const page = await notes();
    await within(page).findByText("Note 11");
    expect(within(page).getAllByRole("listitem")).toHaveLength(12);
    expect(within(page).queryByRole("button", { name: /^Show \d+ more/u })).toBeNull();
  });

  it("draws nothing for a note with no level, and the level's gauge and word for one that has it", async () => {
    snapshot = withPins([
      { ...NOTE, id: "NL", level: "NONE", text: "", title: "No level here" },
      { ...NOTE, id: "LO", level: "LOW", text: "", title: "A low one" },
    ]);
    renderNotes();
    const bare = await rowOf("No level here");
    expect(bare.getAttribute("aria-label")).toBe("Note NL");
    expect(bare.querySelector('[data-slot="level-bars"]')).toBeNull();
    expect(within(bare).queryByText("no level")).toBeNull();
    const low = await rowOf("A low one");
    expect(low.getAttribute("aria-label")).toBe("Note LO, low");
    expect(low.querySelector('[data-slot="level-bars"]')).not.toBeNull();
    expect(within(low).getByText("low")).toBeTruthy();
  });

  it("says when the workspace hides its pins and how to show them again, listing none", async () => {
    snapshot = { ...fixture, sections: { ...fixture.sections, pins: false } };
    renderNotes();
    const page = await notes();
    expect(await within(page).findByText("Notes are off")).toBeTruthy();
    expect(within(page).queryByText("Freeze deploys until Friday")).toBeNull();
  });

  const MARKED = {
    ...NOTE,
    done: new Date(Date.now() - 2 * 3_600_000).toISOString(),
    ended: "done",
    expires: null,
    id: "H",
    title: "Sign in to Slack again",
  };

  const MERGED = {
    ...NOTE,
    done: new Date(Date.now() - 3_600_000).toISOString(),
    ended: "pr",
    id: "M",
    title: "Merge the billing fix",
    until: { kind: "pr", ref: "Les-Sherpas/overlord#687" },
  };

  it("keeps what ended out of the open list, folded under Done with why and when", async () => {
    snapshot = { ...fixture, status: { ...fixture.status, pins_done: [MARKED, MERGED] } };
    renderNotes();
    const aside = await notes();
    await within(aside).findByText("Freeze deploys until Friday");
    expect(within(aside).queryByText("Merge the billing fix")).toBeNull();
    const toggle = await within(aside).findByRole("button", { name: /^Done 2$/u });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(toggle);
    expect(await within(aside).findByText("Sign in to Slack again")).toBeTruthy();
    expect(within(aside).getByText("Marked done")).toBeTruthy();
    expect(within(aside).getByText(/ended 2h ago/u)).toBeTruthy();
    expect(within(aside).getByText("#687 merged or closed")).toBeTruthy();
    expect(
      within(aside).queryByRole("button", { name: /^Undo: reopen Merge the billing fix/u }),
      "a pin its pull request ended would leave again at once",
    ).toBeNull();
  });

  it("shows no Done part while nothing ended", async () => {
    renderNotes();
    const aside = await notes();
    await within(aside).findByText("Freeze deploys until Friday");
    expect(within(aside).queryByRole("button", { name: /^Done/u })).toBeNull();
  });

  it("reopens a note marked done on Undo from Done", async () => {
    snapshot = { ...fixture, status: { ...fixture.status, pins_done: [MARKED] } };
    renderNotes();
    const aside = await notes();
    await userEvent.click(await within(aside).findByRole("button", { name: /^Done 1$/u }));
    await userEvent.click(
      await within(aside).findByRole("button", { name: /^Undo: reopen Sign in to Slack/u }),
    );
    await waitFor(() =>
      expect(
        calls.find((c) => c.method === "POST" && c.path === `/api/pins/${MARKED.id}/undone`),
      ).toMatchObject({ query: { project: PROJECT } }),
    );
    await waitFor(() => expect(lastNotice()).toMatchObject({ kind: "success", title: "Reopened" }));
  });

  it("offers Undo on a pin marked done for as long as a todo's, which brings the pin back", async () => {
    renderNotes();
    const aside = await notes();
    await userEvent.click(
      await within(aside).findByRole("button", { name: "Mark done: Freeze deploys until Friday" }),
    );
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: "Freeze deploys until Friday",
        kind: "success",
        title: "Marked done",
        undo: { ms: 6000 },
      }),
    );
    lastNotice()?.undo?.run();
    await waitFor(() =>
      expect(
        calls.find((c) => c.method === "POST" && c.path === "/api/pins/H/undone"),
      ).toMatchObject({ query: { project: PROJECT } }),
    );
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({
        body: "Freeze deploys until Friday",
        kind: "success",
        title: "Back",
      }),
    );
  });

  it("lists notes and documents in one list under one heading, the most urgent first, each named by its kind", async () => {
    snapshot = withPins([
      NOTE,
      DOC,
      {
        ...NOTE,
        created: "2027-01-15T07:00:00Z",
        id: "N",
        level: "HIGH",
        text: "",
        title: "Ship it",
      },
    ]);
    const router = renderNotes();
    const section = await notes();
    await within(section).findByText("Ship it");
    expect(screen.queryAllByRole("tab")).toHaveLength(0);
    const rows = within(section).getAllByRole("listitem");
    expect(rows.map((r) => r.textContent?.match(/(?:Document):/u)?.[0] ?? "Note")).toEqual([
      "Note",
      "Note",
      "Document:",
    ]);
    expect(rows[0]?.getAttribute("aria-label")).toBe("Note N, high");
    expect(rows[0]?.textContent).toContain("Ship it");
    await userEvent.click(
      within(section).getByRole("button", { name: /^Document:\s*Merge queue review/u }),
    );
    // It opens in the dock's Files tab, and the URL carries it.
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({
        file: "/tmp/ws/reports/merge-queue-review.md",
      }),
    );
  });

  it("narrows the list to one kind while both are pinned", async () => {
    snapshot = withPins([NOTE, DOC]);
    renderNotes();
    const filter = await screen.findByRole("group", { name: "Show" });
    const section = await notes();
    await userEvent.click(within(filter).getByRole("button", { name: "Documents 1" }));
    expect(within(section).getAllByRole("listitem")).toHaveLength(1);
    expect(within(section).queryByText("Freeze deploys until Friday")).toBeNull();
    await userEvent.click(within(filter).getByRole("button", { name: "All 2" }));
    expect(within(section).getAllByRole("listitem")).toHaveLength(2);
  });

  it("shows every pin again once the picked kind ran out and came back", async () => {
    snapshot = withPins([NOTE, DOC]);
    renderNotes();
    const filter = await screen.findByRole("group", { name: "Show" });
    await userEvent.click(within(filter).getByRole("button", { name: "Documents 1" }));
    snapshot = withPins([NOTE]);
    await userEvent.click(
      await screen.findByRole("button", { name: "Mark done: Merge queue review" }),
    );
    await waitFor(() => expect(screen.queryByRole("group", { name: "Show" })).toBeNull());
    snapshot = withPins([NOTE, DOC, { ...NOTE, id: "X", text: "", title: "Second note" }]);
    await userEvent.click(
      screen.getByRole("button", { name: "Mark done: Freeze deploys until Friday" }),
    );
    const section = await notes();
    await within(section).findByText("Second note");
    expect(within(section).getAllByRole("listitem")).toHaveLength(3);
    expect(
      within(await screen.findByRole("group", { name: "Show" }))
        .getByRole("button", { name: /^All/u })
        .getAttribute("aria-pressed"),
    ).toBe("true");
  });

  it.each([
    ["notes", [NOTE], "Note"],
    ["documents", [DOC], "Document"],
  ])("lists %s alone without a filter", async (_, pins, kind) => {
    snapshot = withPins(pins);
    renderNotes();
    const section = await notes();
    const [only] = await within(section).findAllByRole("listitem");
    expect(only?.textContent).toContain(
      kind === "Note" ? "Freeze deploys until Friday" : "Document:",
    );
    expect(screen.queryByRole("group", { name: "Show" })).toBeNull();
  });

  it("lists a published artifact's pin, opening it in the dock's Artifacts tab", async () => {
    snapshot = withPins([
      {
        ...NOTE,
        id: "A1",
        kind: "note",
        source: "artifact:art-k3j9x2qd",
        text: "",
        title: "Billing options",
      },
    ]);
    renderNotes();
    const found = await rowOf("Billing options");
    expect(await within(found).findByText("open")).toBeTruthy();
    expect(screen.getByTestId("opened").textContent).toBe("nothing");
    await userEvent.click(
      within(found).getByRole("button", { name: /^Artifact:\s*Billing options/u }),
    );
    expect(screen.getByTestId("opened").textContent).toBe("art-k3j9x2qd in artifacts");
  });

  it("says what appears here while nothing is pinned", async () => {
    snapshot = withPins([]);
    renderNotes();
    const page = await notes();
    expect(await within(page).findByText("Nothing to keep in mind")).toBeTruthy();
    expect(
      within(page).getByText(
        "Notes and documents the lead pins for you appear here, the most urgent on top.",
      ),
    ).toBeTruthy();
  });
});
