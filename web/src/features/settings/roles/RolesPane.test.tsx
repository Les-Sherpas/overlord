import type {
  BlastRadiusV1,
  RoleAccess,
  RoleV1,
  SettingRow,
  Settings,
} from "@overlord/api/client/types.gen";
import { type Call, type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import { SAMPLE_ASSEMBLY } from "@overlord/api/testing/prompts";
import {
  blastOf,
  PART_TEXTS,
  PARTS,
  ROLES,
  ROLES_WITH_MISSING_PART,
} from "@overlord/api/testing/roles";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { SettingsPage } from "../SettingsPage";

// The passkeys block reads the router's location; its own tests cover it.
vi.mock("@/features/auth/PasskeysSection", () => ({ PasskeysSection: () => null }));

const PROJECT = "/test/workspace";

const row = (o: Partial<SettingRow> & Pick<SettingRow, "id" | "label">): SettingRow => ({
  applies: "restart",
  changed: false,
  control: { k: "access", kind: "mcp" },
  note: "",
  section: "Roles",
  set: ["config", "set"],
  source: "s",
  tab: "sessions",
  value: "",
  visible: true,
  ...o,
});

const SETTINGS: Settings = {
  rows: [
    row({
      control: { k: "model" },
      id: "workspace.model",
      label: "Main session model, the workspace default",
      value: "mimic/one",
    }),
    row({ control: { k: "model" }, id: "reviewers.model", label: "Reviewer model" }),
    ...(["lead", "worker", "reviewer"] as const).flatMap((role) => [
      row({
        id: `sessions.mcp.${role}`,
        label: `MCP servers of the ${role}`,
        value: role === "worker" ? "-slack,-gone" : "",
      }),
      row({
        control: { k: "access", kind: "skills" },
        id: `sessions.skills.${role}`,
        label: `Skills of the ${role}`,
      }),
    ]),
    // A part's override the parser refuses, carried over from before parts: it belongs to no one role.
    row({
      applies: "live",
      control: { k: "prompt" },
      default: '[[rule]]\nid = "session"\n',
      id: "prompt.common",
      label: "Common prompt",
      note: "Who the session is. A part of the roles' prompts, edited under Roles.",
      prompt: {
        defaultChanged: false,
        kind: "template",
        overridden: true,
        placeholders: [],
        required: [],
        setTs: null,
        words: [],
      },
      value: '[[rule]]\nid = "only"\n</rule>\n',
      warning:
        "this override does not parse (line 3): the shipped default runs until you fix it or revert it",
    }),
    row({
      control: { k: "model" },
      id: "model.fallback",
      label: "Fallback model",
      section: "Models",
      value: "",
    }),
  ],
  sections: ["Roles", "Models"],
  tabs: [
    {
      groups: ["Roles", "Models"],
      id: "sessions",
      label: "Sessions",
      lead: "What each role reads.",
    },
  ],
};

let calls: Call[];
/** What `GET /api/role-access` answers. */
let roleAccess: RoleAccess;
/** How the Role access reads are answered instead of `roleAccess`, when set. */
let roleAccessAnswer: Handler | undefined;
/** What a part's preview answers, by default every reader of it with one changed rule. */
let preview: Handler;
/** What a part's write answers, by default its new revision. */
let written: Handler;
/** What `GET /api/roles` answers, by default every role on its shipped stack. */
let roles: { readonly roles: readonly RoleV1[] };
/** What a stack's preview answers, by default nothing in the way and the worker's revision 2. */
let stackPreview: Handler;

const answered = (part: string): unknown => ({
  briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
  part,
  revision: 4,
});

const NO_REACH: BlastRadiusV1 = {
  confirm: { revision: 2, roles: ["worker"] },
  problems: [],
  roles: [],
  sessions: { nextDispatch: [], nextStart: [], paneGone: [], toldNow: [] },
};

function Harness() {
  const [view, setView] = useState({ q: "", section: "roles" });
  return (
    <SettingsPage
      onQuery={(q) => setView((v) => ({ ...v, q }))}
      onSection={(section) => setView((v) => ({ ...v, section }))}
      project={PROJECT}
      query={view.q}
      section={view.section}
    />
  );
}

beforeEach(() => {
  roleAccessAnswer = undefined;
  roleAccess = {
    servers: ["exa", "linear", "slack"],
    serversOff: ["linear"],
    sessions: [
      { current: false, name: "Ann", role: "worker" },
      { current: true, name: "Bob", role: "worker" },
    ],
    skills: ["research", "lint-fix"],
    skillsOff: [],
    verbs: [
      { role: "worker", verbs: [{ name: "subject_note", summary: "Add a milestone note." }] },
      { role: "reviewer", verbs: [{ name: "review_verdict", summary: "Give a verdict." }] },
    ],
    verbsError: null,
  };
  preview = ({ params }) => blastOf(params.id ?? "", "ask");
  written = ({ params }) => answered(params.id ?? "");
  roles = ROLES;
  stackPreview = () => NO_REACH;
  calls = serve({
    "DELETE /api/parts/:id/rules/:rule": (r) => written(r),
    "GET /api/models": () => ({ models: ["mimic/one", "mimic/two"], no_tool_choice: [] }),
    "GET /api/parts": () => ({ parts: PARTS }),
    "GET /api/parts/:id": ({ params }) => PART_TEXTS[params.id ?? ""],
    "GET /api/role-access": (r) =>
      roleAccessAnswer === undefined ? roleAccess : roleAccessAnswer(r),
    "GET /api/roles": () => roles,
    "GET /api/roles/:role/assembly": () => SAMPLE_ASSEMBLY,
    "GET /api/settings": () => SETTINGS,
    "POST /api/parts/:id/preview": (r) => preview(r),
    "POST /api/parts/:id/rules": (r) => written(r),
    "POST /api/roles/:role/stack/preview": (r) => stackPreview(r),
    "PUT /api/parts/:id/blocks/:block": (r) => written(r),
    "PUT /api/parts/:id/rules/:rule": (r) => written(r),
    "PUT /api/roles/:role/stack": ({ params }) => ({
      briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
      revision: 3,
      role: params.role,
    }),
  });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <SidebarProvider>
        <Harness />
      </SidebarProvider>
    </QueryClientProvider>,
  );
});

const writes = () => calls.filter((c) => c.method !== "GET" && !c.path.endsWith("/preview"));
const previews = () => calls.filter((c) => c.path.endsWith("/preview"));

async function pickRole(name: string): Promise<HTMLElement> {
  const roles = await screen.findByRole("navigation", { name: "Roles" });
  await userEvent.click(within(roles).getByRole("button", { name: new RegExp(`^${name}`, "u") }));
  return screen.findByRole("region", { name });
}

async function openPart(title: string): Promise<void> {
  const parts = await screen.findByRole("list", { name: /^Parts a /u });
  await userEvent.click(within(parts).getByRole("button", { name: new RegExp(title, "u") }));
}

describe("Settings → Roles", () => {
  it("lists each role with its sessions, and a role's parts in reading order with who reads them and their rules", async () => {
    const worker = await pickRole("Worker");
    expect(within(worker).getByText("3 sessions: Ann, Bob, Cy")).toBeTruthy();
    const parts = within(worker).getByRole("list", { name: "Parts a worker reads" });
    const rows = within(parts)
      .getAllByRole("button")
      .map((b) => b.textContent);
    expect(rows).toEqual([
      "1Common promptshared · used by 6 roles2 rulesOpen",
      "2Merge procedureshared · used by 4 roles3 rulesOpen",
      "3Peersshared · used by 5 roles1 rule · 1 generatedOpen",
      "4Delivery basicsshared · used by 3 roles2 rulesOpen",
      "5Delegate to ompshared · used by 2 roles2 rulesOpen",
      "6Workerthis role· edited here4 rules · 1 yours · 1 offOpen",
    ]);
    const texts = within(worker).getByRole("list", { name: "Overlord's texts a worker reads" });
    expect(
      within(texts)
        .getAllByRole("listitem")
        .map((li) => li.firstChild?.textContent),
    ).toEqual([
      "Instructions of Overlord's MCP servergenerated by Overlord · read in omp's part · 6 lines",
      "Overlord's toolsgenerated by Overlord · read in omp's part · 24 tools",
      "How to read this promptgenerated by Overlord · first in its prompt · 7 lines",
    ]);
  });

  it("shows the peers rule locked in its part: no switch, no edit", async () => {
    await pickRole("Worker");
    await openPart("Peers");
    const rules = await screen.findByRole("list", { name: "Rules of Peers" });
    const peers = rules.querySelector('[data-rule="peers"]') as HTMLElement;
    expect(within(peers).getByText("generated by Overlord, read-only")).toBeTruthy();
    expect(within(peers).queryByRole("switch")).toBeNull();
    expect(within(peers).queryByRole("button")).toBeNull();
  });

  it("opens a part in place on its header, its rules with their origin and examples, and its footer", async () => {
    await pickRole("Worker");
    await openPart("Worker");
    const rules = await screen.findByRole("list", { name: "Rules of Worker" });
    const ask = rules.querySelector('[data-rule="ask"]') as HTMLElement;
    expect(within(ask).getByText("shipped · pass · fail")).toBeTruthy();
    const ticket = rules.querySelector('[data-rule="ticket"]') as HTMLElement;
    expect(within(ticket).getByText("edited · no examples")).toBeTruthy();
    const off = rules.querySelector('[data-rule="speed-over-history"]') as HTMLElement;
    expect(within(off).getByText("shipped · no examples · off")).toBeTruthy();
    expect(
      (within(off).getByRole("switch", { name: "Rule speed-over-history on" }) as HTMLElement)
        .ariaChecked,
    ).toBe("false");
    expect(screen.getByText("A task reaches you as a prompt: start it.")).toBeTruthy();
  });

  it("saves an edit of a role's own part as soon as its preview finds nothing to confirm", async () => {
    preview = ({ params }) => ({
      ...blastOf(params.id ?? "", "ask"),
      confirm: { revision: 3, roles: ["worker"] },
    });
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
    const text = screen.getByRole("textbox", { name: "Rule ask: text" });
    await userEvent.clear(text);
    await userEvent.type(text, "Decide yourself.");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(previews()[0]?.body).toEqual({
      change: { op: "editRule", rule: "ask", text: "Decide yourself." },
    });
    expect(writes()[0]).toMatchObject({
      body: { confirm: { revision: 3, roles: ["worker"] }, text: "Decide yourself." },
      method: "PUT",
      path: "/api/parts/worker/rules/ask",
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(await screen.findByRole("button", { name: "Edit rule ask" })).toBeTruthy();
  });

  it("asks before a shared part's edit is saved, naming the roles, sessions, rules and diff, then writes what the preview showed", async () => {
    await pickRole("Worker");
    await openPart("Common prompt");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule voice" }));
    expect(screen.queryByText(/This part is shared/u)).toBeNull();
    const text = screen.getByRole("textbox", { name: "Rule voice: text" });
    await userEvent.type(text, " Always.");
    expect(
      screen.getByText(
        /saving changes it for 6 roles \(Main session · Worker · Documentalist.*and their 8 sessions/u,
      ),
    ).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Change “Common prompt” for 6 roles?",
    });
    expect(writes()).toEqual([]);
    expect(
      within(dialog).getByText(
        /2 told now · 6 at their next dispatch · all 8 at their next start/u,
      ),
    ).toBeTruthy();
    expect(within(dialog).getByText("Told now: Ada, Ann")).toBeTruthy();
    expect(within(dialog).getByText("changed: ask · added: none · removed: none")).toBeTruthy();
    expect(within(dialog).getByLabelText("Diff of the prompt").textContent).toContain(
      "the new text",
    );
    await userEvent.type(within(dialog).getByRole("textbox"), "firmer");
    await userEvent.click(within(dialog).getByRole("button", { name: "Change for 6 roles" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: {
        confirm: {
          revision: 0,
          roles: ["lead", "worker", "documentalist", "reviewer", "orchestrator", "sweeper"],
        },
        note: "firmer",
        text: "Before you speak for the user, read their voice and follow it. Always.",
      },
      path: "/api/parts/common/rules/voice",
    });
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("says why a save is refused at the field and writes nothing", async () => {
    preview = ({ params }) =>
      ({
        ...blastOf(params.id ?? "", "ask"),
        problems: [
          {
            detail: "`{{ NOPE }}` is no value of this stack",
            kind: "placeholderMissing",
            role: "worker",
          },
        ],
      }) satisfies BlastRadiusV1;
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " {{ NOPE }}");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Worker: `{{ NOPE }}` is no value of this stack")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(writes()).toEqual([]);
  });

  it("keeps the confirm open with what saving does now when the part moved since its preview", async () => {
    written = () =>
      Response.json({ error: "part `common` moved since the preview" }, { status: 409 });
    await pickRole("Worker");
    await openPart("Common prompt");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule session" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule session: text" }), " Hi.");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Change for 6 roles" }));
    expect(
      await within(dialog).findByText(
        /part `common` moved since the preview Below is what saving does now\./u,
      ),
    ).toBeTruthy();
    expect(previews()).toHaveLength(2);
  });

  it("keeps an open draft of a rule's text when its switch saves", async () => {
    preview = ({ params }) => ({
      ...blastOf(params.id ?? "", "x"),
      confirm: { revision: 3, roles: ["worker"] },
    });
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " Still typing.");
    await userEvent.click(screen.getByRole("switch", { name: "Rule ask on" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(
      (screen.getByRole("textbox", { name: "Rule ask: text" }) as HTMLTextAreaElement).value,
    ).toMatch(/Still typing\.$/u);
  });

  it("switches a shipped rule off through the same confirm, and adds a rule of the workspace's own", async () => {
    preview = ({ params }) => ({
      ...blastOf(params.id ?? "", "x"),
      confirm: { revision: 3, roles: ["worker"] },
    });
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("switch", { name: "Rule ask on" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { active: false },
      path: "/api/parts/worker/rules/ask",
    });
    await userEvent.click(screen.getByRole("button", { name: "Add a rule" }));
    const add = screen.getByRole("button", { name: "Add the rule" }) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    await userEvent.type(screen.getByRole("textbox", { name: /^Id: lowercase/u }), "ask");
    expect(screen.getByText("This part already has a rule `ask`.")).toBeTruthy();
    await userEvent.clear(screen.getByRole("textbox", { name: /^Id: lowercase/u }));
    await userEvent.type(screen.getByRole("textbox", { name: /^Id: lowercase/u }), "cite-sources");
    await userEvent.type(
      screen.getByRole("textbox", { name: "New rule: text" }),
      "Cite your sources.",
    );
    await userEvent.click(screen.getByRole("button", { name: "Add a pass example" }));
    await userEvent.type(
      screen.getByRole("textbox", { name: "Pass: the rule followed" }),
      "A link per claim.",
    );
    await userEvent.click(add);
    await vi.waitFor(() => expect(writes()).toHaveLength(2));
    expect(writes()[1]).toMatchObject({
      body: {
        examples: [{ kind: "pass", text: "A link per claim." }],
        id: "cite-sources",
        text: "Cite your sources.",
      },
      method: "POST",
      path: "/api/parts/worker/rules",
    });
  });

  it("lists, name by name, what a role is allowed and not: its servers and skills under their setting, then its verbs", async () => {
    const worker = await pickRole("Worker");
    await userEvent.click(within(worker).getByRole("tab", { name: "Access" }));
    const servers = await within(worker).findByRole("list", { name: "MCP servers" });
    expect(servers.querySelector('[data-setting="sessions.mcp.worker"]')).not.toBeNull();
    expect(worker.querySelector('[data-setting="sessions.mcp.lead"]')).toBeNull();
    const named = (list: HTMLElement, name: string) =>
      within(within(list).getByRole("list", { name }))
        .getAllByRole("listitem")
        .map((li) => li.textContent);
    expect(await within(servers).findByRole("list", { name: "Allowed · 1" })).toBeTruthy();
    expect(named(servers, "Allowed · 1")).toEqual(["exa"]);
    expect(named(servers, "Not allowed · 1")).toEqual(["slack"]);
    expect(named(servers, "Turned off · 1")).toEqual(["linear"]);
    expect(named(servers, "Not installed · 1")).toEqual(["gone"]);
    const skills = within(worker).getByRole("list", { name: "Skills" });
    expect(named(skills, "Allowed · 2")).toEqual(["research", "lint-fix"]);
    expect(within(skills).getByText("None")).toBeTruthy();
    const verbs = within(worker).getByRole("list", { name: "Overlord's verbs" });
    expect(named(verbs, "Allowed verbs")).toEqual(["subject_noteAdd a milestone note."]);
    expect(named(verbs, "Not allowed · 1")).toEqual(["review_verdict"]);
    expect(
      within(worker).getByText(
        "Still on the access they started with: Ann. They get this one at their next start.",
      ),
    ).toBeTruthy();
  });

  it("shows the first names of a long list and the rest on demand", async () => {
    roleAccess = { ...roleAccess, skills: Array.from({ length: 30 }, (_, i) => `skill-${i}`) };
    const worker = await pickRole("Worker");
    await userEvent.click(within(worker).getByRole("tab", { name: "Access" }));
    const skills = await within(worker).findByRole("list", { name: "Skills" });
    const allowed = await within(skills).findByRole("list", { name: "Allowed · 30" });
    expect(within(allowed).getAllByRole("listitem")).toHaveLength(24);
    await userEvent.click(within(skills).getByRole("button", { name: "Show all 30" }));
    expect(within(allowed).getAllByRole("listitem")).toHaveLength(30);
    await userEvent.click(within(skills).getByRole("button", { name: "Show fewer" }));
    expect(within(allowed).getAllByRole("listitem")).toHaveLength(24);
  });

  it("says why the names could not be read instead of reading forever, and reads them again on Try again", async () => {
    roleAccessAnswer = () => Response.json({ error: "mcp.json: not JSON" }, { status: 409 });
    const worker = await pickRole("Worker");
    await userEvent.click(within(worker).getByRole("tab", { name: "Access" }));
    expect(
      await within(worker).findByText(
        "The installed servers and skills could not be read: mcp.json: not JSON",
      ),
    ).toBeTruthy();
    expect(within(worker).getByText("The installed servers could not be read.")).toBeTruthy();
    expect(within(worker).getByText("The verbs could not be read.")).toBeTruthy();
    expect(within(worker).queryByText(/^Reading/u)).toBeNull();
    roleAccessAnswer = undefined;
    await userEvent.click(within(worker).getByRole("button", { name: "Try again" }));
    const servers = within(worker).getByRole("list", { name: "MCP servers" });
    expect(await within(servers).findByRole("list", { name: "Allowed · 1" })).toBeTruthy();
    expect(within(worker).queryByText(/could not be read/u)).toBeNull();
  });

  it("says why the verbs could not be read in place of them, and still lists the servers and skills", async () => {
    roleAccess = {
      ...roleAccess,
      verbs: [],
      verbsError: "vigie.enabled is on or off, not `maybe`",
    };
    const worker = await pickRole("Worker");
    await userEvent.click(within(worker).getByRole("tab", { name: "Access" }));
    const servers = await within(worker).findByRole("list", { name: "MCP servers" });
    expect(await within(servers).findByRole("list", { name: "Allowed · 1" })).toBeTruthy();
    const skills = within(worker).getByRole("list", { name: "Skills" });
    expect(within(skills).getByRole("list", { name: "Allowed · 2" })).toBeTruthy();
    const verbs = within(worker).getByRole("list", { name: "Overlord's verbs" });
    expect(
      within(verbs).getByText(
        "The verbs could not be read: vigie.enabled is on or off, not `maybe`",
      ),
    ).toBeTruthy();
    expect(within(verbs).queryByRole("list", { name: "Allowed verbs" })).toBeNull();
    expect(within(worker).queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("says where a role without a model of its own gets one", async () => {
    const worker = await pickRole("Worker");
    await userEvent.click(within(worker).getByRole("tab", { name: "Model" }));
    expect(
      within(worker).getByText(/A worker runs on the workspace default, the main session's model/u),
    ).toBeTruthy();
    await userEvent.click(within(worker).getByRole("button", { name: "The main session's model" }));
    const lead = await screen.findByRole("region", { name: "Main session" });
    expect(lead.querySelector('[data-setting="workspace.model"]')).not.toBeNull();
  });

  it("reads a role's final prompt only once its tab is opened", async () => {
    const worker = await pickRole("Worker");
    expect(calls.some((c) => c.path.endsWith("/assembly"))).toBe(false);
    await userEvent.click(within(worker).getByRole("tab", { name: "Final prompt" }));
    await vi.waitFor(() =>
      expect(calls.some((c) => c.path === "/api/roles/worker/assembly")).toBe(true),
    );
  });

  it("opens the role and tab of a Roles row a search finds", async () => {
    await screen.findByRole("navigation", { name: "Roles" });
    const search = screen.getByRole("searchbox");
    await userEvent.type(search, "Skills of the reviewer{Enter}");
    const reviewer = await screen.findByRole("region", { name: "Reviewer" });
    expect(
      (within(reviewer).getByRole("tab", { name: "Access" }) as HTMLElement).ariaSelected,
    ).toBe("true");
  });

  it("draws a part's override the parser refuses above the roles, with its refusal and its editor", async () => {
    const overrides = await screen.findByRole("region", { name: "Overrides to fix" });
    expect(overrides.textContent).toContain("This override does not parse (line 3)");
    expect(within(overrides).getByRole("button", { name: "Edit Common prompt" })).toBeTruthy();
    const worker = await pickRole("Worker");
    expect(worker.textContent).not.toContain("does not parse");
  });

  it("lists a part the workspace no longer has as missing, and removes it from the stack", async () => {
    roles = ROLES_WITH_MISSING_PART;
    const worker = await pickRole("Worker");
    expect(within(worker).getByText(/^no part `retired-part`/u)).toBeTruthy();
    const missing = worker.querySelector('[data-state="missing"]') as HTMLElement;
    expect(missing.textContent).toBe(
      "3retired-partMissing: no part has this id any more. Remove it to render the role's prompt.",
    );
    await userEvent.click(
      within(missing).getByRole("button", {
        name: "Remove missing part retired-part from the stack",
      }),
    );
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    const includes = [
      "common",
      "merge",
      "peers",
      "delivery-basics",
      "delegate-to-omp",
      "worker",
    ].map((part) => ({ disabledRules: part === "merge" ? ["slot-ready"] : [], part }));
    expect(previews()[0]).toMatchObject({
      body: { includes },
      path: "/api/roles/worker/stack/preview",
    });
    expect(writes()[0]).toMatchObject({
      body: { confirm: { revision: 2, roles: ["worker"] }, includes },
      method: "PUT",
      path: "/api/roles/worker/stack",
    });
    await vi.waitFor(() =>
      expect(calls.filter((c) => c.method === "GET" && c.path === "/api/roles")).toHaveLength(2),
    );
  });

  it("says why a missing part's removal is refused and writes nothing", async () => {
    roles = ROLES_WITH_MISSING_PART;
    stackPreview = () => ({
      ...NO_REACH,
      problems: [
        { detail: "the worker stack reads part `merge` twice", kind: "stack", role: "worker" },
      ],
    });
    const worker = await pickRole("Worker");
    await userEvent.click(
      within(worker).getByRole("button", {
        name: "Remove missing part retired-part from the stack",
      }),
    );
    expect(
      await within(worker).findByText("Worker: the worker stack reads part `merge` twice"),
    ).toBeTruthy();
    expect(writes()).toEqual([]);
  });
});
