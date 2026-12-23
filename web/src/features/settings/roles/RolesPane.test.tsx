import { getApiRolesQueryKey } from "@overlord/api/client/@tanstack/react-query.gen";
import type {
  BlastRadiusV1,
  BlockV1,
  IncludeV1,
  PartSummaryV1,
  PartV1,
  RoleAccess,
  RoleModelBodyV1,
  RoleV1,
  SettingRow,
  Settings,
} from "@overlord/api/client/types.gen";
import { zExampleV1, zRulePlaceV1 } from "@overlord/api/client/zod.gen";
import { type Call, type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import { SAMPLE_ASSEMBLY } from "@overlord/api/testing/prompts";
import {
  blastOf,
  PART_TEXTS,
  PARTS,
  ROLES,
  ROLES_WITH_MISSING_PART,
} from "@overlord/api/testing/roles";
import { modelSelection } from "@overlord/core/models";
import { sectionMeta } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { SettingsPage } from "../SettingsPage";

const PROJECT = "/test/workspace";

const row = (o: Partial<SettingRow> & Pick<SettingRow, "id" | "label">): SettingRow => ({
  applies: "restart",
  changed: false,
  control: { k: "access", kind: "mcp" },
  note: "",
  section: "Roles",
  set: ["config", "set"],
  source: "s",
  value: "",
  visible: true,
  ...o,
});

const SETTINGS: Settings = {
  rows: [
    ...(["lead", "worker", "orchestrator"] as const).flatMap((role) => [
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
      row({
        control: { k: "switch" },
        id: `sessions.browser.${role}`,
        label: `Server browser of the ${role}`,
        value: role === "orchestrator" ? "off" : "on",
      }),
      row({
        control: { k: "switch" },
        id: `sessions.lenses.${role}`,
        label: `Lenses of the ${role}`,
        value: "off",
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
      part: "Overrides to fix",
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
  sections: sectionMeta("Models", "Roles"),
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
/** What a role stack's preview answers, by default that role alone, one rule added. */
let stackPreview: Handler;
/** What a role stack's write answers, by default its new revision. */
let stackWritten: Handler;
/** What a role model's write answers, by default the model and effort it was sent. */
let modelWritten: Handler;
/** The roles, the parts and each part's text overlordd answers now: a test changes them as a write would. */
let roles: readonly RoleV1[];
let rolesAnswer: Handler;
let modelEfforts: Record<string, readonly string[]>;
let queryClient: QueryClient;
let parts: readonly PartSummaryV1[];
let texts: Readonly<Record<string, PartV1 | undefined>>;

function holdResponse() {
  let release!: () => void;
  const promise = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { promise, release };
}

const answered = (part: string, revision = 4) => ({
  briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
  part,
  revision,
});

/**
 * A write as overlordd answers it once the merge procedure is forked for the worker: the copy `merge-worker`, its rules
 * the workspace's own each placed after the one before it, read by the worker in place of the merge procedure.
 */
const forkMergeForWorker: Handler = ({ params, path }) => {
  if (!path.endsWith("/fork")) {
    return answered(params.id ?? "");
  }
  const merge = PARTS.find((p) => p.id === "merge") as PartSummaryV1;
  const copy: PartSummaryV1 = {
    ...merge,
    forkedFrom: { part: "merge", revision: 0, sourceMoved: false },
    id: "merge-worker",
    owner: "workspace",
    role: "worker",
    scope: "local",
    title: "Merge procedure for worker",
    usedBy: [{ disabledRules: [], position: 5, role: "worker" }],
  };
  parts = [...PARTS, copy];
  const source = PART_TEXTS.merge as PartV1;
  texts = {
    ...PART_TEXTS,
    "merge-worker": {
      ...source,
      part: copy,
      rules: source.rules.map((r, at) => ({
        ...r,
        edited: true,
        origin: "workspace" as const,
        place:
          at === 0
            ? ({ at: "first" } as const)
            : ({ at: "after", rule: source.rules[at - 1]?.id ?? "" } as const),
        repoTemplate: null,
      })),
    },
  };
  roles = ROLES.roles.map((r) =>
    r.role === "worker"
      ? {
          ...r,
          stack: [
            ...r.stack.filter((i) => i.part !== "merge" && i.part !== "worker"),
            {
              disabledRules: [],
              kind: "ruled",
              part: "merge-worker",
              position: 5,
              scope: "local",
              state: "present",
              title: copy.title,
              usedBy: 1,
            } satisfies IncludeV1,
            ...r.stack.filter((i) => i.part === "worker"),
          ].map((i, at) => ({ ...i, position: at + 1 })),
        }
      : r,
  );
  return answered("merge-worker");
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

/** A stack preview of `role`, over the stack `GET /api/roles` answers now (its revision). */
const stackBlast = (role: RoleV1["role"]): BlastRadiusV1 => ({
  confirm: { revision: roles.find((r) => r.role === role)?.revision ?? 0, roles: [role] },
  problems: [],
  roles: [
    {
      role,
      ruleDiff: { added: ["slot-roles"], changed: [], removed: [] },
      textDiff: '@@ -1 +1,2 @@\n+<rule id="slot-roles">',
    },
  ],
  sessions: { nextDispatch: [], nextStart: ["Ada"], paneGone: [], toldNow: ["Ada"] },
});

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
      { role: "orchestrator", verbs: [{ name: "merge_call", summary: "Call a ready slot." }] },
    ],
    verbsError: null,
  };
  preview = ({ params }) => blastOf(params.id ?? "", "ask");
  written = ({ params }) => answered(params.id ?? "");
  stackPreview = ({ params }) => stackBlast((params.role ?? "lead") as RoleV1["role"]);
  stackWritten = ({ params }) => ({
    briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
    revision: 3,
    role: params.role,
  });
  modelWritten = ({ body, params }) => {
    const sent = body as RoleModelBodyV1;
    const lead = roles.find((r) => r.role === "lead")?.model;
    const startsOnModel =
      sent.model ?? (params.role === "lead" ? null : (lead?.startsOnModel ?? lead?.model ?? null));
    const inheritedEffort = lead?.startsOnEffort ?? lead?.configuredEffort ?? lead?.effort;
    const startsOnEffort =
      startsOnModel === null
        ? null
        : (sent.configuredEffort ??
          sent.effort ??
          (inheritedEffort != null && modelEfforts[startsOnModel]?.includes(inheritedEffort)
            ? inheritedEffort
            : null));
    const model = {
      ...sent,
      startsOn: startsOnModel === null ? null : modelSelection(startsOnModel, startsOnEffort),
      ...(startsOnModel === null ? {} : { startsOnModel }),
      ...(startsOnEffort === null ? {} : { startsOnEffort }),
    };
    roles = roles.map((r) => (r.role === params.role ? { ...r, model } : r));
    return model;
  };
  roles = ROLES.roles;
  rolesAnswer = () => ({ roles });
  modelEfforts = {
    "mimic/claude-opus-5-5": ["auto", "off", "medium", "xhigh"],
    "mimic/claude-sonnet-5-5": ["low", "high"],
    "mimic/two": ["xhigh", "high", "persistent"],
    "openai-codex/gpt-6.1-terra": ["auto", "high", "persistent"],
  };
  parts = PARTS;
  texts = PART_TEXTS;
  calls = serve({
    "DELETE /api/parts/:id": (r) => written(r),
    "DELETE /api/parts/:id/rules/:rule": (r) => written(r),
    "GET /api/models": () => ({
      efforts: modelEfforts,
      models: Object.keys(modelEfforts),
      no_tool_choice: [],
    }),
    "GET /api/parts": () => ({ parts }),
    "GET /api/parts/:id": ({ params }) => texts[params.id ?? ""],
    // A saved part reads its history to tell which rules have one; PartHistory.test.tsx covers it.
    "GET /api/parts/:id/revisions": ({ params }) => ({ part: params.id, revisions: [] }),
    "GET /api/role-access": (r) =>
      roleAccessAnswer === undefined ? roleAccess : roleAccessAnswer(r),
    "GET /api/roles": (r) => rolesAnswer(r),
    "GET /api/roles/:role/assembly": () => SAMPLE_ASSEMBLY,
    "GET /api/settings": () => SETTINGS,
    "POST /api/parts": (r) => written(r),
    "POST /api/parts/:id/fork": (r) => written(r),
    "POST /api/parts/:id/preview": (r) => preview(r),
    "POST /api/parts/:id/rules": (r) => written(r),
    "POST /api/roles/:role/stack/preview": (r) => stackPreview(r),
    "PUT /api/parts/:id/blocks/:block": (r) => written(r),
    "PUT /api/parts/:id/rules/:rule": (r) => written(r),
    "PUT /api/roles/:role/model": (r) => modelWritten(r),
    "PUT /api/roles/:role/stack": (r) => stackWritten(r),
  });
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <SidebarProvider>
        <Harness />
      </SidebarProvider>
    </QueryClientProvider>,
  );
});

afterEach(() => {
  Reflect.deleteProperty(Element.prototype, "scrollIntoView");
});

const writes = () => calls.filter((c) => c.method !== "GET" && !c.path.endsWith("/preview"));
const previews = () => calls.filter((c) => c.path.endsWith("/preview"));
/** How many times the roles were read. */
const rolesReads = () => calls.filter((c) => c.method === "GET" && c.path === "/api/roles").length;

async function pickRole(name: string): Promise<HTMLElement> {
  const list = await screen.findByRole("list", { name: "Roles" });
  await userEvent.click(within(list).getByRole("button", { name: new RegExp(`^${name}`, "u") }));
  return screen.findByRole("region", { name });
}

async function pickShared(name: string): Promise<HTMLElement> {
  const list = await screen.findByRole("list", { name: "Shared parts" });
  await userEvent.click(within(list).getByRole("button", { name: new RegExp(`^${name}`, "u") }));
  return screen.findByRole("region", { name });
}

/** Opens or closes a part in the role's stack by the button that toggles it (its name starts with its place). */
async function openPart(title: string): Promise<void> {
  const list = await screen.findByRole("list", { name: /^Parts a /u });
  await userEvent.click(
    within(list).getByRole("button", { name: new RegExp(`^\\d+\\s*${title}`, "u") }),
  );
}

describe("Settings → Roles", () => {
  it("lists each role with its sessions, and a role's parts in reading order with who reads them and their rules", async () => {
    const worker = await pickRole("Worker");
    expect(within(worker).getByText("3 sessions: Ann, Bob, Cy")).toBeTruthy();
    const list = within(worker).getByRole("list", { name: "Parts a worker reads" });
    const rows = [...list.querySelectorAll("button[aria-expanded]")].map((b) => b.textContent);
    expect(rows).toEqual([
      "1Common promptsharedused by 4 roles2 rulesOpen",
      "2Merge proceduresharedused by 2 roles3 rulesOpen",
      "3Peerssharedgenerated by Overlord, read-only1 rule · 1 generatedOpen",
      "4Delivery basicssharedused by 2 roles3 rulesOpen",
      "5Delegate to ompsharedused by 2 roles1 ruleOpen",
      "6Workerthis role· edited here4 rules · 1 yours · 1 offOpen",
    ]);
    expect(within(list).getAllByRole("button", { name: /^The page of /u })).toHaveLength(5);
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

  it("shows the peers part read-only: its rule locked, no rule to add, no fork or exclude", async () => {
    await pickRole("Worker");
    await openPart("Peers");
    const rules = await screen.findByRole("list", { name: "Rules of Peers" });
    const peers = rules.querySelector('[data-rule="peers"]') as HTMLElement;
    expect(within(peers).getByText("generated by Overlord, read-only")).toBeTruthy();
    expect(within(peers).queryByRole("switch")).toBeNull();
    expect(within(peers).queryByRole("button")).toBeNull();
    expect(within(rules).queryByRole("button", { name: "Add a rule" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Fork for Worker" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Exclude from Worker" })).toBeNull();
  });

  it("keeps an edit saved over the peers rule before Overlord wrote it, and drops it through the confirm", async () => {
    const peers = PART_TEXTS.peers as PartV1;
    texts = {
      ...PART_TEXTS,
      peers: { ...peers, rules: peers.rules.map((r) => ({ ...r, edited: true })) },
    };
    await pickRole("Worker");
    await openPart("Peers");
    const rules = await screen.findByRole("list", { name: "Rules of Peers" });
    const rule = rules.querySelector('[data-rule="peers"]') as HTMLElement;
    expect(
      within(rule).getByText("generated by Overlord, read-only · edited before Overlord wrote it"),
    ).toBeTruthy();
    await userEvent.click(within(rule).getByRole("button", { name: "Use the shipped rule" }));
    const dialog = await screen.findByRole("dialog", { name: "Change “Peers” for 3 roles?" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Change for 3 roles" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({ method: "DELETE", path: "/api/parts/peers/rules/peers" });
  });

  it("opens a part in place on its header, its rules with their origin and examples, and its footer", async () => {
    await pickRole("Worker");
    await openPart("Worker");
    const rules = await screen.findByRole("list", { name: "Rules of Worker" });
    const ask = rules.querySelector('[data-rule="ask"]') as HTMLElement;
    expect(within(ask).getByText("shipped · pass · fail")).toBeTruthy();
    const ticket = rules.querySelector('[data-rule="ticket"]') as HTMLElement;
    expect(within(ticket).getByText("edited · no examples")).toBeTruthy();
    const off = rules.querySelector('[data-rule="follow-ups"]') as HTMLElement;
    expect(within(off).getByText("shipped · no examples · off")).toBeTruthy();
    expect(
      (within(off).getByRole("switch", { name: "Rule follow-ups on" }) as HTMLElement).ariaChecked,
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
    await pickRole("Orchestrator");
    await pickRole("Worker");
    expect(screen.queryByRole("textbox", { name: "Rule ask: text" })).toBeNull();
  });

  it("asks before a shared part's edit is saved, naming the roles, sessions, rules and diff, then writes what the preview showed", async () => {
    await pickRole("Worker");
    await openPart("Common prompt");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule voice" }));
    expect(screen.queryByRole("region", { name: "This part is shared" })).toBeNull();
    const text = screen.getByRole("textbox", { name: "Rule voice: text" });
    await userEvent.type(text, " Always.");
    expect(
      screen.getByText(
        /saving changes it for 4 roles \(Main session · Worker · Documentalist.*and their 6 sessions/u,
      ),
    ).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Change “Common prompt” for 4 roles?",
    });
    expect(writes()).toEqual([]);
    expect(
      within(dialog).getByText(
        /2 told now · 4 at their next dispatch · all 6 at their next start/u,
      ),
    ).toBeTruthy();
    expect(within(dialog).getByText("Told now: Ada, Ann")).toBeTruthy();
    expect(within(dialog).getByText("changed: ask · added: none · removed: none")).toBeTruthy();
    expect(within(dialog).getByLabelText("Diff of the prompt").textContent).toContain(
      "the new text",
    );
    await userEvent.type(within(dialog).getByRole("textbox"), "firmer");
    await userEvent.click(within(dialog).getByRole("button", { name: "Change for 4 roles" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: {
        confirm: {
          revision: 0,
          roles: ["lead", "worker", "documentalist", "orchestrator"],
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
    await userEvent.click(within(dialog).getByRole("button", { name: "Change for 4 roles" }));
    expect(
      await within(dialog).findByText(
        /part `common` moved since the preview Below is what saving does now\./u,
      ),
    ).toBeTruthy();
    expect(previews()).toHaveLength(2);
  });

  it("titles a shared part's confirm by the roles whose prompt changes, not by every reader", async () => {
    preview = ({ params }) => {
      const blast = blastOf(params.id ?? "", "voice");
      return { ...blast, roles: blast.roles.slice(0, 2) };
    };
    await pickRole("Worker");
    await openPart("Common prompt");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule voice" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule voice: text" }), " Always.");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Change “Common prompt” for 2 roles?",
    });
    expect(within(dialog).getByRole("button", { name: "Change for 2 roles" })).toBeTruthy();
  });

  describe("two edits of one rule at once", () => {
    /** The worker part as another tab saves rule `ask` with `template`: its next revision. */
    const savedElsewhere = (template: string) => {
      const worker = texts.worker as PartV1;
      texts = {
        ...texts,
        worker: {
          ...worker,
          part: { ...worker.part, revision: worker.part.revision + 1 },
          rules: worker.rules.map((r) => (r.id === "ask" ? { ...r, template } : r)),
        },
      };
    };

    beforeEach(() => {
      // A preview reads the part as overlordd has it now.
      preview = ({ params }) => ({
        ...blastOf(params.id ?? "", "ask"),
        confirm: { revision: texts[params.id ?? ""]?.part.revision ?? 0, roles: ["worker"] },
      });
    });

    it("refuses a draft typed over a text saved since, shows that text, and saves it only once reapplied", async () => {
      await pickRole("Worker");
      await openPart("Worker");
      await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
      await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " Mine.");
      savedElsewhere("Ask only what the code cannot answer.");
      const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
      await userEvent.click(save);
      const moved = (await screen.findByText("Changed since you opened it")).closest(
        "[data-callout]",
      ) as HTMLElement;
      expect(moved.textContent).toContain("Ask only what the code cannot answer.");
      expect(previews()).toEqual([]);
      expect(writes()).toEqual([]);
      expect(save.disabled).toBe(true);
      expect(
        (screen.getByRole("textbox", { name: "Rule ask: text" }) as HTMLTextAreaElement).value,
      ).toMatch(/ Mine\.$/u);
      await userEvent.click(within(moved).getByRole("button", { name: "Reapply my edit" }));
      expect(screen.queryByText("Changed since you opened it")).toBeNull();
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      await vi.waitFor(() => expect(writes()).toHaveLength(1));
      expect(writes()[0]).toMatchObject({
        body: { confirm: { revision: 4 }, text: expect.stringMatching(/ Mine\.$/u) },
        path: "/api/parts/worker/rules/ask",
      });
    });

    it("saves a draft over another rule's edit saved since, which it leaves as it is", async () => {
      await pickRole("Worker");
      await openPart("Worker");
      await userEvent.click(await screen.findByRole("button", { name: "Edit rule ticket" }));
      await userEvent.type(screen.getByRole("textbox", { name: "Rule ticket: text" }), " Mine.");
      savedElsewhere("Ask only what the code cannot answer.");
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      await vi.waitFor(() => expect(writes()).toHaveLength(1));
      expect(writes()[0]).toMatchObject({
        body: { confirm: { revision: 4 } },
        path: "/api/parts/worker/rules/ticket",
      });
    });

    it("refuses a draft when the part moves between its read and its preview, and reads it again", async () => {
      preview = ({ params }) => ({
        ...blastOf(params.id ?? "", "ask"),
        confirm: { revision: 5, roles: ["worker"] },
      });
      await pickRole("Worker");
      await openPart("Worker");
      await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
      await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " Mine.");
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(
        await screen.findByText(/^This part changed since it was read \(revision 3, now 5\)/u),
      ).toBeTruthy();
      expect(writes()).toEqual([]);
      expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("preserves newer block text after an earlier save and lets it be saved next", async () => {
      const first = holdResponse();
      written = async ({ body }) => {
        await first.promise;
        const worker = texts.worker as PartV1;
        if (
          typeof body !== "object" ||
          body === null ||
          !("text" in body) ||
          typeof body.text !== "string"
        ) {
          throw new Error("Expected a text edit");
        }
        const text = body.text;
        const revision = worker.part.revision + 1;
        texts = {
          ...texts,
          worker: {
            ...worker,
            footer: { ...(worker.footer as BlockV1), template: text },
            part: { ...worker.part, revision },
          },
        };
        return answered("worker", revision);
      };
      await pickRole("Worker");
      await openPart("Worker");
      await userEvent.click(
        await screen.findByRole("button", { name: "Edit the footer of Worker" }),
      );
      const footer = screen.getByRole("textbox", { name: "Worker: footer" });
      fireEvent.change(footer, { target: { value: "First footer." } });
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      await vi.waitFor(() => expect(writes()).toHaveLength(1));
      fireEvent.change(footer, { target: { value: "First footer. More." } });
      await act(async () => first.release());

      const save = screen.getByRole("button", { name: "Save" });
      await vi.waitFor(() => expect((save as HTMLButtonElement).disabled).toBe(false));
      expect(
        (screen.getByRole("textbox", { name: "Worker: footer" }) as HTMLTextAreaElement).value,
      ).toBe("First footer. More.");
      await userEvent.click(save);
      await vi.waitFor(() =>
        expect(writes().at(1)?.body).toMatchObject({ text: "First footer. More." }),
      );
    });

    it.each([{ reopened: false }, { reopened: true }])(
      "preserves a newer example without reverting an acknowledged rule edit (reopened: $reopened)",
      async ({ reopened }) => {
        const first = holdResponse();
        written = async ({ body }) => {
          await first.promise;
          if (
            typeof body === "object" &&
            body !== null &&
            "text" in body &&
            typeof body.text === "string"
          ) {
            savedElsewhere(body.text);
          }
          return answered("worker");
        };
        await pickRole("Worker");
        await openPart("Worker");
        await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
        const submitted = "First version of the rule.";
        fireEvent.change(screen.getByRole("textbox", { name: "Rule ask: text" }), {
          target: { value: submitted },
        });
        await userEvent.click(screen.getByRole("button", { name: "Save" }));
        await vi.waitFor(() => expect(writes().at(0)?.body).toMatchObject({ text: submitted }));

        if (reopened) {
          await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
          await userEvent.click(screen.getByRole("button", { name: "Edit rule ask" }));
        }
        const example = screen.getByRole<HTMLTextAreaElement>("textbox", {
          name: "Pass: the rule followed",
        });
        const newer = `${example.value} More.`;
        fireEvent.change(example, { target: { value: newer } });
        await act(async () => first.release());

        const save = screen.getByRole<HTMLButtonElement>("button", { name: "Save" });
        await vi.waitFor(() => expect(save.disabled).toBe(false));
        expect(screen.getByRole("textbox", { name: "Rule ask: text" })).toHaveProperty(
          "value",
          submitted,
        );
        expect(example.value).toBe(newer);
        await userEvent.click(save);
        await vi.waitFor(() =>
          expect(writes().at(1)?.body).toMatchObject({
            examples: expect.arrayContaining([expect.objectContaining({ text: newer })]),
          }),
        );
        expect(writes().at(1)?.body).not.toHaveProperty("text");
      },
    );

    it.each([
      { advance: false, conflict: false, edit: "fail", scenario: "reopened" },
      { advance: true, conflict: false, edit: "fail", scenario: "reopened on a newer revision" },
      {
        advance: false,
        conflict: false,
        edit: "padded-local",
        scenario: "reopened with whitespace",
      },
      {
        advance: false,
        conflict: false,
        edit: "padded-agreement",
        scenario: "reopened with the same change plus whitespace",
      },
      {
        advance: false,
        conflict: false,
        edit: "padded-base",
        scenario: "acknowledging a whitespace-only change to the reopened editor's changed row",
      },
      {
        advance: false,
        conflict: false,
        edit: "blank-appended",
        scenario: "a blank appended before submitting",
      },
      {
        advance: false,
        conflict: false,
        edit: "blank-reopened",
        scenario: "a blank appended after reopening",
      },
      {
        advance: false,
        conflict: false,
        edit: "blank-next-save",
        scenario: "a blank appended while saving that remains aligned on the next save",
      },
      {
        advance: false,
        conflict: true,
        edit: "replace-submitted",
        scenario: "a row replaced before submitting and a blank appended",
      },
      { advance: false, conflict: true, edit: "pass", scenario: "reopened with an overlap" },
      { advance: false, conflict: true, edit: "replace", scenario: "reopened with a replaced row" },
      { advance: false, conflict: false, edit: "undo", scenario: "undone in the same editor" },
    ])("settles acknowledged examples ($scenario)", async ({ advance, edit, conflict }) => {
      const first = holdResponse();
      let reply = first;
      written = async ({ body }) => {
        await reply.promise;
        const worker = texts.worker as PartV1;
        if (typeof body !== "object" || body === null || !("examples" in body)) {
          throw new Error("Expected an examples edit");
        }
        const examples = zExampleV1.array().parse(body.examples);
        const text = "text" in body && typeof body.text === "string" ? body.text : undefined;
        const revision = worker.part.revision + 1;
        texts = {
          ...texts,
          worker: {
            ...worker,
            part: { ...worker.part, revision },
            rules: worker.rules.map((r) =>
              r.id === "ask" ? { ...r, examples, template: text ?? r.template } : r,
            ),
          },
        };
        return answered("worker", revision);
      };
      if (edit === "padded-base") {
        const worker = texts.worker as PartV1;
        texts = {
          ...texts,
          worker: {
            ...worker,
            rules: worker.rules.map((r) =>
              r.id === "ask"
                ? {
                    ...r,
                    examples: r.examples.map((e) =>
                      e.kind === "fail" ? { ...e, text: `${e.text} ` } : e,
                    ),
                  }
                : r,
            ),
          },
        };
      }
      await pickRole("Worker");
      await openPart("Worker");
      const open = () => userEvent.click(screen.getByRole("button", { name: "Edit rule ask" }));
      const pass = () =>
        screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Pass: the rule followed" });
      const failRows = () =>
        screen.getAllByRole<HTMLTextAreaElement>("textbox", { name: "Fail: the rule broken" });
      const fail = () => {
        const first = failRows()[0];
        if (!first) {
          throw new Error("Missing first fail example");
        }
        return first;
      };
      const text = () => screen.getByRole("textbox", { name: "Rule ask: text" });
      await open();
      const originalPass = pass().value;
      const originalFail = fail().value;
      const submittedPass = "The spec leaves the limit open: choose a safe value.";
      const submittedText = "Decide reversible choices and record them.";
      fireEvent.change(pass(), { target: { value: submittedPass } });
      fireEvent.change(text(), { target: { value: submittedText } });
      const addFail = () =>
        userEvent.click(screen.getByRole("button", { name: "Add a fail example" }));
      const removeFail = () =>
        userEvent.click(screen.getByRole("button", { name: "Remove the fail example 2" }));
      if (edit === "replace-submitted") {
        await removeFail();
        await addFail();
        fireEvent.change(fail(), { target: { value: originalFail } });
      }
      if (edit === "blank-appended" || edit === "replace-submitted") {
        await addFail();
      }
      if (advance) {
        const worker = texts.worker as PartV1;
        texts = {
          ...texts,
          worker: {
            ...worker,
            part: { ...worker.part, revision: worker.part.revision + 1 },
            rules: worker.rules.map((r) =>
              r.id === "ticket" ? { ...r, template: "An unrelated rule changed." } : r,
            ),
          },
        };
      }
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      await vi.waitFor(() =>
        expect(writes()[0]?.body).toMatchObject({
          confirm: { revision: advance ? 4 : 3 },
          examples: [
            { kind: "pass", text: submittedPass },
            { kind: "fail", text: originalFail.trim() },
          ],
        }),
      );
      if (advance) {
        await screen.findByText("An unrelated rule changed.");
      }

      if (edit !== "undo" && edit !== "blank-next-save") {
        await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
        await open();
        expect(pass().value).toBe(originalPass);
      }
      const newer = "The second edit.";
      if (edit === "replace") {
        await removeFail();
        await addFail();
      }
      if (edit === "padded-local" || edit === "padded-agreement") {
        fireEvent.change(pass(), {
          target: { value: `${edit === "padded-local" ? originalPass : submittedPass} ` },
        });
      }
      if (edit === "undo" || edit === "pass") {
        fireEvent.change(pass(), { target: { value: edit === "undo" ? originalPass : newer } });
      } else {
        fireEvent.change(fail(), { target: { value: newer } });
      }
      const blank = edit === "blank-reopened" || edit === "blank-next-save";
      if (blank) {
        await addFail();
      }
      await act(async () => first.release());
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));

      const save = screen.getByRole<HTMLButtonElement>("button", { name: "Save" });
      if (conflict) {
        await vi.waitFor(() => expect(text()).toHaveProperty("value", submittedText));
        expect(screen.getByText("Changed since you opened it")).toBeTruthy();
        expect(save.disabled).toBe(true);
        expect(edit === "pass" ? pass().value : fail().value).toBe(newer);
        expect(writes()).toHaveLength(1);
        return;
      }

      await vi.waitFor(() => expect(save.disabled).toBe(false));
      expect(text()).toHaveProperty("value", submittedText);
      const expected = [
        { kind: "pass", text: edit === "undo" ? originalPass : submittedPass },
        { kind: "fail", text: edit === "undo" ? originalFail : newer },
      ];
      expect([pass().value, fail().value]).toEqual(expected.map((example) => example.text));
      if (blank) {
        expect(failRows().map(({ value }) => value)).toEqual([newer, ""]);
      }
      const second = holdResponse();
      if (edit === "blank-next-save") {
        reply = second;
      }
      await userEvent.click(save);
      await vi.waitFor(() =>
        expect(writes()[1]?.body).toMatchObject({
          confirm: { revision: advance ? 5 : 4 },
          examples: expected,
        }),
      );
      expect(writes()[1]?.body).not.toHaveProperty("text");

      if (edit === "blank-next-save") {
        await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
        await open();
        expect(fail().value).toBe(originalFail);
        const thirdPass = "The third, independently edited example.";
        fireEvent.change(pass(), { target: { value: thirdPass } });
        await act(async () => second.release());
        await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
        expect([pass().value, fail().value]).toEqual([thirdPass, newer]);
        expect(screen.queryByText("Changed since you opened it")).toBeNull();
        await userEvent.click(screen.getByRole("button", { name: "Save" }));
        await vi.waitFor(() =>
          expect(writes()[2]?.body).toMatchObject({
            confirm: { revision: 5 },
            examples: [
              { kind: "pass", text: thirdPass },
              { kind: "fail", text: newer },
            ],
          }),
        );
      }
    });

    it("keeps a move back to the original position picked during a save", async () => {
      const first = holdResponse();
      written = async ({ body }) => {
        await first.promise;
        const worker = texts.worker as PartV1;
        if (typeof body !== "object" || body === null || !("place" in body)) {
          throw new Error("Expected a move");
        }
        const place = zRulePlaceV1.parse(body.place);
        const revision = worker.part.revision + 1;
        texts = {
          ...texts,
          worker: {
            ...worker,
            part: { ...worker.part, revision },
            rules: worker.rules.map((r) => (r.id === "red-ci" ? { ...r, place } : r)),
          },
        };
        return answered("worker", revision);
      };
      await pickRole("Worker");
      await openPart("Worker");
      await userEvent.click(await screen.findByRole("button", { name: "Edit rule red-ci" }));
      const place = screen.getByRole("combobox", { name: "Read in the part" });
      expect(place).toHaveProperty("value", "shipped");
      await userEvent.selectOptions(place, "first");
      const save = screen.getByRole("button", { name: "Save" });
      await userEvent.click(save);
      await vi.waitFor(() => expect(writes()[0]?.body).toMatchObject({ place: { at: "first" } }));

      await userEvent.selectOptions(place, "shipped");
      await act(async () => first.release());
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));

      expect(place).toHaveProperty("value", "shipped");
      expect(save).toHaveProperty("disabled", false);
      expect(screen.queryByText("Changed since you opened it")).toBeNull();
      await userEvent.click(save);
      await vi.waitFor(() =>
        expect(writes()[1]).toMatchObject({
          body: { confirm: { revision: 4 }, place: { at: "shipped" } },
          path: "/api/parts/worker/rules/red-ci",
        }),
      );
    });

    it("refuses a block's draft typed over a text saved since, and drops it on demand", async () => {
      await pickRole("Worker");
      await openPart("Worker");
      await userEvent.click(
        await screen.findByRole("button", { name: "Edit the footer of Worker" }),
      );
      await userEvent.type(screen.getByRole("textbox", { name: "Worker: footer" }), " Now.");
      const worker = texts.worker as PartV1;
      texts = {
        ...texts,
        worker: {
          ...worker,
          footer: { ...(worker.footer as BlockV1), template: "Start a task as soon as it comes." },
          part: { ...worker.part, revision: 4 },
        },
      };
      await userEvent.click(screen.getByRole("button", { name: "Save" }));
      const moved = (await screen.findByText("Changed since you opened it")).closest(
        "[data-callout]",
      ) as HTMLElement;
      expect(moved.textContent).toContain("Start a task as soon as it comes.");
      expect(writes()).toEqual([]);
      await userEvent.click(within(moved).getByRole("button", { name: "Drop my edit" }));
      expect(screen.queryByRole("textbox", { name: "Worker: footer" })).toBeNull();
      expect(screen.getByText("Start a task as soon as it comes.")).toBeTruthy();
    });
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

  it("locks only the new rule's form during a delayed add, then shows the saved rule", async () => {
    const addResponse = holdResponse();
    preview = ({ params }) => ({
      ...blastOf(params.id ?? "", "cite-sources"),
      confirm: { revision: 3, roles: ["worker"] },
    });
    written = async () => {
      await addResponse.promise;
      const worker = texts.worker as PartV1;
      texts = {
        ...texts,
        worker: {
          ...worker,
          part: { ...worker.part, revision: 4 },
          rules: [
            ...worker.rules,
            {
              active: true,
              baseMoved: false,
              edited: false,
              examples: [{ kind: "pass", text: "A link per claim." }],
              generated: null,
              id: "cite-sources",
              origin: "workspace",
              part: "worker",
              place: { at: "shipped" },
              repoTemplate: null,
              template: "Cite your sources.",
              text: "Cite your sources.",
              when: "always",
            },
          ],
        },
      };
      return answered("worker");
    };
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Add a rule" }));
    const id = screen.getByRole("textbox", { name: /^Id: lowercase/u });
    const text = screen.getByRole("textbox", { name: "New rule: text" });
    await userEvent.type(id, "cite-sources");
    await userEvent.type(text, "Cite your sources.");
    await userEvent.click(screen.getByRole("button", { name: "Add a pass example" }));
    const example = screen.getByRole("textbox", { name: "Pass: the rule followed" });
    await userEvent.type(example, "A link per claim.");
    await userEvent.click(screen.getByRole("button", { name: "Add the rule" }));
    await vi.waitFor(() => expect(writes()[0]?.path).toBe("/api/parts/worker/rules"));

    await userEvent.type(text, " Newer text.");
    expect(text).toHaveProperty("value", "Cite your sources.");
    await userEvent.type(example, " Newer example.");
    expect(example).toHaveProperty("value", "A link per claim.");
    await userEvent.type(id, "-again");
    expect(id).toHaveProperty("value", "cite-sources");
    await userEvent.selectOptions(
      screen.getByRole("combobox", { name: "Read in the part" }),
      "first",
    );
    expect(screen.getByRole("combobox", { name: "Read in the part" })).toHaveProperty(
      "value",
      "shipped",
    );
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(text).toBe(screen.getByRole("textbox", { name: "New rule: text" }));
    await userEvent.click(screen.getByRole("button", { name: "Edit rule ask" }));
    expect(screen.getByRole("textbox", { name: "Rule ask: text" })).toBeTruthy();

    await pickRole("Orchestrator");
    await pickRole("Worker");
    const reopened = await screen.findByRole("textbox", { name: "New rule: text" });
    await userEvent.type(reopened, " After returning.");
    expect(reopened).toHaveProperty("value", "Cite your sources.");

    await act(async () => addResponse.release());
    expect(await screen.findByRole("button", { name: "Add a rule" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Edit rule cite-sources" })).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "New rule: text" })).toBeNull();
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
    expect(named(verbs, "Not allowed · 1")).toEqual(["merge_call"]);
    expect(
      within(worker).getByText(
        "Still on the access they started with: Ann. They get this one at their next start.",
      ),
    ).toBeTruthy();
  });

  it("puts the lenses switch in the Access tab of the worker, off as stored", async () => {
    const worker = await pickRole("Worker");
    await userEvent.click(within(worker).getByRole("tab", { name: "Access" }));
    const list = await within(worker).findByRole("list", { name: "Lenses" });
    expect(list.querySelector('[data-setting="sessions.lenses.worker"]')).not.toBeNull();
    expect(within(list).getByRole("switch", { checked: false })).toBeTruthy();
  });

  it("puts each role's server-browser switch in its Access tab, on or off as stored, and never among the overrides to fix", async () => {
    const orchestrator = await pickRole("Orchestrator");
    await userEvent.click(within(orchestrator).getByRole("tab", { name: "Access" }));
    const list = await within(orchestrator).findByRole("list", { name: "Server browser" });
    expect(list.querySelector('[data-setting="sessions.browser.orchestrator"]')).not.toBeNull();
    expect(orchestrator.querySelector('[data-setting="sessions.browser.worker"]')).toBeNull();
    expect(within(list).getByRole("switch", { checked: false })).toBeTruthy();
    expect(
      within(await screen.findByRole("region", { name: "Overrides to fix" })).queryByText(
        /Server browser/u,
      ),
    ).toBeNull();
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

  describe("a role's model and effort", () => {
    async function modelTab(name: string): Promise<HTMLElement> {
      const role = await pickRole(name);
      await userEvent.click(within(role).getByRole("tab", { name: "Model" }));
      return role;
    }

    /** What picker `name` shows chosen: the model's searchable field, the effort's select. */
    const shown = (role: HTMLElement, name: string) => {
      const picker = within(role).getByRole("combobox", { name });
      return picker instanceof HTMLInputElement
        ? picker.value
        : picker.querySelector('[data-slot="select-value"]')?.textContent;
    };

    /** The role model writes sent, each its path and body. */
    const modelWrites = () =>
      writes()
        .filter((c) => c.path.endsWith("/model"))
        .map(({ body, path }) => ({ body, path }));

    async function pick(role: HTMLElement, picker: string, option: RegExp): Promise<void> {
      await userEvent.click(within(role).getByRole("combobox", { name: picker }));
      await userEvent.click(await screen.findByRole("option", { name: option }));
    }

    it("shows a role following the main session's, and what a new session of it starts on", async () => {
      const worker = await modelTab("Worker");
      expect(shown(worker, "Model")).toBe("Same as the main session");
      expect(shown(worker, "Effort")).toBe("Inherited when supported");
      expect(
        within(worker).getByText(
          "A new worker starts on Claude Opus 5.5 at medium effort; a live one keeps the model it runs.",
        ),
      ).toBeTruthy();
    });

    it("shows a role's own model and effort", async () => {
      const orchestrator = await modelTab("Orchestrator");
      expect(shown(orchestrator, "Model")).toBe("Claude Sonnet 5.5");
      expect(shown(orchestrator, "Effort")).toBe("high");
    });

    it("keeps a removed model visible so the user knows what a replacement will change", async () => {
      delete modelEfforts["mimic/claude-sonnet-5-5"];
      roles = ROLES.roles.map((r) =>
        r.role === "orchestrator"
          ? {
              ...r,
              model: {
                effort: "high",
                launchError: "the saved model is no longer in OMP's picker",
                model: "mimic/claude-sonnet-5-5",
                startsOn: null,
              },
            }
          : r,
      );
      const orchestrator = await modelTab("Orchestrator");
      expect(
        within(orchestrator).getByText(/Launch unavailable.*the saved model is no longer/u),
      ).toBeTruthy();
      expect(within(orchestrator).queryByText(/a new .*agent's default model/iu)).toBeNull();
      expect(shown(orchestrator, "Model")).toBe("Claude Sonnet 5.5");
      expect(
        within(orchestrator).getByText(
          "Saved model “mimic/claude-sonnet-5-5” is no longer listed. Search to replace it.",
        ),
      ).toBeTruthy();
      expect(
        within(orchestrator).getByText("Effort “high” is unavailable for this model."),
      ).toBeTruthy();
    });

    it("says the main session's model and effort are not set when it has none", async () => {
      roles = ROLES.roles.map((r) =>
        r.role === "lead" ? { ...r, model: { effort: null, model: null, startsOn: null } } : r,
      );
      const lead = await modelTab("Main session");
      expect(shown(lead, "Model")).toBe("Not set");
      expect(within(lead).queryByRole("combobox", { name: "Effort" })).toBeNull();
      expect(within(lead).getByText("Unavailable")).toBeTruthy();
      expect(
        within(lead).getByText(
          "A new main session starts on the agent's default model; a live one keeps the model it runs.",
        ),
      ).toBeTruthy();
    });

    it("writes a picked model at once, then a picked effort with that model kept", async () => {
      const worker = await modelTab("Worker");
      await pick(worker, "Model", /^Two/u);
      await vi.waitFor(() =>
        expect(modelWrites()).toEqual([
          { body: { effort: null, model: "mimic/two" }, path: "/api/roles/worker/model" },
        ]),
      );
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
      expect(shown(worker, "Model")).toBe("Two");
      await pick(worker, "Effort", /^xhigh$/u);
      await vi.waitFor(() =>
        expect(modelWrites().at(-1)).toEqual({
          body: { effort: "xhigh", model: "mimic/two" },
          path: "/api/roles/worker/model",
        }),
      );
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
      await pick(worker, "Model", /^Same as the main session/u);
      await vi.waitFor(() =>
        expect(modelWrites().at(-1)?.body).toEqual({ effort: "xhigh", model: null }),
      );
    });

    it("only offers new persistent effort for a model that advertises it", async () => {
      const worker = await modelTab("Worker");
      await userEvent.click(within(worker).getByRole("combobox", { name: "Effort" }));
      await screen.findByRole("option", { name: "auto" });
      expect(screen.queryByRole("option", { name: "persistent" })).toBeNull();
      await userEvent.keyboard("{Escape}");

      await pick(worker, "Model", /^Two/u);
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
      await pick(worker, "Effort", /^persistent$/u);
      await vi.waitFor(() =>
        expect(modelWrites().at(-1)?.body).toEqual({
          configuredEffort: "persistent",
          effort: null,
          model: "mimic/two",
        }),
      );
    });

    it("uses the exact inherited model and lets its effort coexist with a literal ID", async () => {
      modelEfforts["mimic/two:high"] = ["low"];
      roles = ROLES.roles.map((r) =>
        r.role === "worker" || r.role === "lead"
          ? {
              ...r,
              model: {
                effort: r.role === "lead" ? ("high" as const) : null,
                model: r.role === "lead" ? "mimic/two" : null,
                startsOn: "mimic/two:high",
                startsOnEffort: "high",
                startsOnModel: "mimic/two",
              },
            }
          : r,
      );
      const worker = await modelTab("Worker");
      expect(shown(worker, "Effort")).toBe("Inherited when supported");
      await pick(worker, "Effort", /^persistent$/u);
      await within(worker).findByText(
        "A new worker starts on Two at persistent effort; a live one keeps the model it runs.",
      );
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
      expect(shown(worker, "Effort")).toBe("persistent");

      await pick(worker, "Effort", /^high$/u);
      await vi.waitFor(() =>
        expect(modelWrites().map(({ body }) => body)).toEqual([
          { configuredEffort: "persistent", effort: null, model: null },
          { effort: "high", model: null },
        ]),
      );
    });

    it.each([
      { effort: null, label: "Inherited when supported" },
      { effort: "high", label: "high" },
    ])(
      "keeps persistent on a model-only write, then allows choosing $label",
      async ({ effort, label }) => {
        roles = ROLES.roles.map((r) =>
          r.role === "worker"
            ? {
                ...r,
                model: {
                  configuredEffort: "persistent",
                  effort: null,
                  model: "openai-codex/gpt-6.1-terra",
                  startsOn: "openai-codex/gpt-6.1-terra:persistent",
                  startsOnEffort: "persistent",
                  startsOnModel: "openai-codex/gpt-6.1-terra",
                },
              }
            : r,
        );
        const worker = await modelTab("Worker");
        expect(shown(worker, "Effort")).toBe("persistent");

        await pick(worker, "Model", /^Two/u);
        await vi.waitFor(() =>
          expect(modelWrites()).toEqual([
            {
              body: { configuredEffort: "persistent", effort: null, model: "mimic/two" },
              path: "/api/roles/worker/model",
            },
          ]),
        );
        await within(worker).findByText(
          "A new worker starts on Two at persistent effort; a live one keeps the model it runs.",
        );
        await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
        expect(shown(worker, "Effort")).toBe("persistent");

        await pick(worker, "Effort", label === "high" ? /^high$/u : /^Inherited when supported$/u);
        await vi.waitFor(() =>
          expect(modelWrites().at(-1)?.body).toEqual({ effort, model: "mimic/two" }),
        );
        await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
        expect(shown(worker, "Effort")).toBe(label);
      },
    );

    it("keeps a model change local until the user replaces an incompatible override", async () => {
      const orchestrator = await modelTab("Orchestrator");
      await pick(orchestrator, "Model", /^Claude Opus 5\.5/u);
      expect(
        within(orchestrator).getByText("Effort “high” is unavailable for this model."),
      ).toBeTruthy();
      expect(modelWrites()).toEqual([]);

      await pick(orchestrator, "Effort", /^xhigh$/u);
      await vi.waitFor(() =>
        expect(modelWrites()).toEqual([
          {
            body: { effort: "xhigh", model: "mimic/claude-opus-5-5" },
            path: "/api/roles/orchestrator/model",
          },
        ]),
      );
    });

    it("lets a role clear a saved effort when it no longer inherits a model", async () => {
      roles = ROLES.roles.map((r) =>
        r.role === "lead" || r.role === "worker"
          ? {
              ...r,
              model: {
                ...(r.role === "worker" ? { configuredEffort: "persistent" } : {}),
                effort: null,
                model: null,
                startsOn: null,
              },
            }
          : r,
      );
      const worker = await modelTab("Worker");
      expect(shown(worker, "Model")).toBe("Same as the main session");
      expect(
        within(worker).getByText("Effort “persistent” is unavailable for this model."),
      ).toBeTruthy();
      await userEvent.click(
        await within(worker).findByRole("button", { name: "Clear effort override" }),
      );
      await vi.waitFor(() =>
        expect(modelWrites()).toEqual([
          { body: { effort: null, model: null }, path: "/api/roles/worker/model" },
        ]),
      );
    });

    it("searches a direct provider in the Main session tab and round-trips its OMP effort", async () => {
      roles = ROLES.roles.map((r) =>
        r.role === "lead" ? { ...r, model: { effort: null, model: null, startsOn: null } } : r,
      );
      const lead = await modelTab("Main session");
      const model = within(lead).getByRole("combobox", { name: "Model" });
      await userEvent.click(model);
      await userEvent.clear(model);
      await userEvent.type(model, "codex");
      await userEvent.click(await screen.findByRole("option", { name: /gpt-6\.1-terra/u }));
      await vi.waitFor(() =>
        expect(modelWrites()).toEqual([
          {
            body: { effort: null, model: "openai-codex/gpt-6.1-terra" },
            path: "/api/roles/lead/model",
          },
        ]),
      );
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));
      await userEvent.click(await within(lead).findByRole("combobox", { name: "Effort" }));
      expect((await screen.findAllByRole("option")).map((option) => option.textContent)).toEqual([
        "auto",
        "high",
        "persistent",
        "Not set",
      ]);
      await userEvent.click(screen.getByRole("option", { name: "persistent" }));
      await vi.waitFor(() =>
        expect(modelWrites().at(-1)?.body).toEqual({
          configuredEffort: "persistent",
          effort: null,
          model: "openai-codex/gpt-6.1-terra",
        }),
      );
      await vi.waitFor(() => expect(shown(lead, "Effort")).toBe("persistent"));
    });

    it("leaves another workspace's cached roles alone when a model write lands", async () => {
      const key = getApiRolesQueryKey({ query: { project: "/test/other" } });
      const other = {
        roles: ROLES.roles.map((r) =>
          r.role === "worker" ? { ...r, model: { ...r.model, effort: "high" as const } } : r,
        ),
      };
      queryClient.setQueryData(key, other);

      const worker = await modelTab("Worker");
      await pick(worker, "Model", /^Two/u);
      await vi.waitFor(() => expect(shown(worker, "Model")).toBe("Two"));
      await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));

      expect(queryClient.getQueryData(key)).toEqual(other);
      expect(queryClient.getQueryState(key)?.isInvalidated).toBe(false);
    });

    it("says a refused write and keeps the role's stored model", async () => {
      modelWritten = () =>
        Response.json({ error: "model 'x' is not a provider/id" }, { status: 409 });
      const orchestrator = await modelTab("Orchestrator");
      await pick(orchestrator, "Effort", /^low$/u);
      expect((await within(orchestrator).findByRole("alert")).textContent).toBe(
        "Not saved: model 'x' is not a provider/id",
      );
      expect(shown(orchestrator, "Effort")).toBe("high");
    });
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
    await screen.findByRole("navigation", { name: "Roles and shared parts" });
    const search = screen.getByRole("searchbox");
    await userEvent.type(search, "Skills of the orchestrator{Enter}");
    const orchestrator = await screen.findByRole("region", { name: "Orchestrator" });
    expect(
      (within(orchestrator).getByRole("tab", { name: "Access" }) as HTMLElement).ariaSelected,
    ).toBe("true");
  });
  it("keeps a part's unsaved text across a role switch, the part open again on its draft", async () => {
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " Draft.");
    await pickRole("Orchestrator");
    expect(screen.queryByRole("textbox", { name: "Rule ask: text" })).toBeNull();
    await pickRole("Worker");
    const text = (await screen.findByRole("textbox", {
      name: "Rule ask: text",
    })) as HTMLTextAreaElement;
    expect(text.value).toMatch(/ Draft\.$/u);
  });

  it("moves a rule after another, first, or back to its place, saved with its edit", async () => {
    preview = ({ params }) => ({
      ...blastOf(params.id ?? "", "red-ci"),
      confirm: { revision: 3, roles: ["worker"] },
    });
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule red-ci" }));
    const place = screen.getByRole("combobox", { name: "Read in the part" });
    expect((place as HTMLSelectElement).value).toBe("shipped");
    expect(within(place).getByRole("option", { name: "Last, before the footer" })).toBeTruthy();
    await userEvent.selectOptions(place, "First in the part");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { place: { at: "first" } },
      method: "PUT",
      path: "/api/parts/worker/rules/red-ci",
    });
  });

  it("lists the shared parts beside the roles, and a shared part's page says who reads it and where", async () => {
    const list = await screen.findByRole("list", { name: "Shared parts" });
    expect(
      within(list)
        .getAllByRole("button")
        .map((b) => b.textContent),
    ).toEqual([
      "Used byevery part by role",
      "Common prompt4 roles",
      "Merge procedure2 roles",
      "Peersgenerated by Overlord",
      "Delivery basics2 roles",
      "Delegate to omp2 roles",
    ]);
    const page = await pickShared("Merge procedure");
    expect(within(page).getByText("shipped · revision 0")).toBeTruthy();
    expect(within(page).getByText("Used by 2 roles · 4 sessions · 3 rules")).toBeTruthy();
    const worker = page.querySelector('[data-role="worker"]') as HTMLElement;
    expect(within(worker).getByText("reads it 2nd")).toBeTruthy();
    const lead = page.querySelector('[data-role="lead"]') as HTMLElement;
    expect(within(lead).getByText("does not read it")).toBeTruthy();
    expect(
      await within(page).findByRole("list", { name: "Rules of Merge procedure" }),
    ).toBeTruthy();
    await userEvent.click(within(worker).getByRole("button", { name: "Open Worker" }));
    expect(await screen.findByRole("region", { name: "Worker" })).toBeTruthy();
  });

  it("includes a shared part in a role, right before its own parts, through the confirm", async () => {
    const page = await pickShared("Merge procedure");
    const lead = page.querySelector('[data-role="lead"]') as HTMLElement;
    await userEvent.click(within(lead).getByRole("button", { name: "Include in Main session" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Include “Merge procedure” in Main session?",
    });
    expect(previews()[0]).toMatchObject({
      body: {
        includes: [
          { disabledRules: [], part: "common" },
          { disabledRules: [], part: "delegate-to-omp" },
          { disabledRules: [], part: "merge" },
          { disabledRules: [], part: "lead-system" },
          { disabledRules: [], part: "lead-personality" },
        ],
      },
      path: "/api/roles/lead/stack/preview",
    });
    expect(
      within(dialog).getByText("changed: none · added: slot-roles · removed: none"),
    ).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Include in Main session" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { confirm: { revision: 0, roles: ["lead"] } },
      method: "PUT",
      path: "/api/roles/lead/stack",
    });
  });

  it("excludes a shared part from a role in place, and offers no exclude for the common prompt", async () => {
    await pickRole("Worker");
    await openPart("Common prompt");
    expect(screen.queryByRole("button", { name: "Exclude from Worker" })).toBeNull();
    await openPart("Common prompt");
    await openPart("Delivery basics");
    await userEvent.click(await screen.findByRole("button", { name: "Exclude from Worker" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Exclude “Delivery basics” from Worker?",
    });
    const sent = previews()[0]?.body as { includes: { part: string }[] } | undefined;
    expect(sent?.includes.map((i) => i.part)).toEqual([
      "common",
      "merge",
      "peers",
      "delegate-to-omp",
      "worker",
    ]);
    await userEvent.click(within(dialog).getByRole("button", { name: "Exclude from Worker" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({ method: "PUT", path: "/api/roles/worker/stack" });
  });

  it("says why a stack change is refused where it was asked, and opens no confirm", async () => {
    stackPreview = ({ params }) => ({
      ...stackBlast((params.role ?? "lead") as RoleV1["role"]),
      problems: [{ detail: "rule `gate` given twice", kind: "idCollision", role: "lead" }],
    });
    const page = await pickShared("Delivery basics");
    const lead = page.querySelector('[data-role="lead"]') as HTMLElement;
    await userEvent.click(within(lead).getByRole("button", { name: "Include in Main session" }));
    expect(await within(page).findByText("Main session: rule `gate` given twice")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(writes()).toEqual([]);
  });

  it("forks a shared part for the role it is edited in, and the copy keeps the text typed", async () => {
    written = forkMergeForWorker;
    await pickRole("Worker");
    await openPart("Merge procedure");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule slot-order" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule slot-order: text" }), " Mine.");
    const panel = screen.getByRole("region", { name: "This part is shared" });
    await userEvent.click(within(panel).getByRole("button", { name: "Fork for Worker" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Fork “Merge procedure” for Worker?",
    });
    expect(previews()[0]?.body).toEqual({ change: { op: "fork", role: "worker" } });
    await userEvent.click(within(dialog).getByRole("button", { name: "Fork for Worker" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { confirm: { revision: 0 }, role: "worker" },
      path: "/api/parts/merge/fork",
    });
    const copy = await screen.findByRole("button", {
      name: /^\d+\s*Merge procedure for worker/u,
    });
    expect(copy.textContent).toContain("forked from Merge procedure at revision 0");
    const text = (await screen.findByRole("textbox", {
      name: "Rule slot-order: text",
    })) as HTMLTextAreaElement;
    expect(text.value).toMatch(/ Mine\.$/u);
    const place = screen.getByRole("combobox", { name: "Read in the part" }) as HTMLSelectElement;
    expect(place.value).toBe("after:slot-roles");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(2));
    expect(writes()[1]).toMatchObject({
      method: "PUT",
      path: "/api/parts/merge-worker/rules/slot-order",
    });
    expect(writes()[1]?.body).not.toHaveProperty("place");
  });

  it("keeps a place picked before a fork on the copy, and a pick of the rule's own place moves it nowhere", async () => {
    written = forkMergeForWorker;
    await pickRole("Worker");
    await openPart("Merge procedure");
    for (const rule of ["slot-order", "slot-ready"]) {
      await userEvent.click(await screen.findByRole("button", { name: `Edit rule ${rule}` }));
      await userEvent.type(screen.getByRole("textbox", { name: `Rule ${rule}: text` }), " Mine.");
    }
    const [order, ready] = screen.getAllByRole("combobox", { name: "Read in the part" });
    await userEvent.selectOptions(order as HTMLElement, "First in the part");
    await userEvent.selectOptions(ready as HTMLElement, "First in the part");
    await userEvent.selectOptions(ready as HTMLElement, "Where it ships");
    const panel = screen.getAllByRole("region", { name: "This part is shared" })[0] as HTMLElement;
    await userEvent.click(within(panel).getByRole("button", { name: "Fork for Worker" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Fork “Merge procedure” for Worker?",
    });
    await userEvent.click(within(dialog).getByRole("button", { name: "Fork for Worker" }));
    await screen.findByRole("button", { name: /^\d+\s*Merge procedure for worker/u });
    await vi.waitFor(() =>
      expect(
        screen
          .getAllByRole("combobox", { name: "Read in the part" })
          .map((s) => (s as HTMLSelectElement).value),
      ).toEqual(["first", "after:slot-order"]),
    );
    for (const save of screen.getAllByRole("button", { name: "Save" })) {
      await userEvent.click(save);
    }
    await vi.waitFor(() => expect(writes()).toHaveLength(3));
    const to = (rule: string) =>
      writes().find((w) => w.path === `/api/parts/merge-worker/rules/${rule}`)?.body;
    expect(to("slot-order")).toMatchObject({ place: { at: "first" } });
    expect(to("slot-ready")).toMatchObject({ text: expect.stringMatching(/ Mine\.$/u) });
    expect(to("slot-ready")).not.toHaveProperty("place");
  });

  it("makes rules of a role's own part shared, previewed then confirmed for the roles picked", async () => {
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Make shared…" }));
    const form = await screen.findByRole("dialog", { name: "Make part of “Worker” shared" });
    await userEvent.click(await within(form).findByRole("checkbox", { name: "ask" }));
    await userEvent.type(within(form).getByRole("textbox", { name: /^Title/u }), "Ask basics");
    await userEvent.type(within(form).getByRole("textbox", { name: /^Id:/u }), "ask-basics");
    await userEvent.click(within(form).getByRole("checkbox", { name: "Orchestrator" }));
    await userEvent.click(within(form).getByRole("button", { name: "Preview" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Make “Ask basics” a shared part read by 2 roles?",
    });
    expect(previews()[0]).toMatchObject({
      body: {
        change: {
          id: "ask-basics",
          op: "promote",
          roles: [
            { position: 6, role: "worker" },
            { position: 5, role: "orchestrator" },
          ],
          rules: ["ask"],
          title: "Ask basics",
        },
      },
      path: "/api/parts/worker/preview",
    });
    await userEvent.click(within(dialog).getByRole("button", { name: "Share with 2 roles" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { from: { part: "worker", rules: ["ask"] }, id: "ask-basics", title: "Ask basics" },
      method: "POST",
      path: "/api/parts",
    });
  });

  it("drops the draft of a rule made shared, a shipped one left switched off in its part too", async () => {
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Edit rule ask" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Rule ask: text" }), " Draft.");
    await userEvent.click(screen.getByRole("button", { name: "Make shared…" }));
    const form = await screen.findByRole("dialog", { name: "Make part of “Worker” shared" });
    await userEvent.click(await within(form).findByRole("checkbox", { name: "ask" }));
    await userEvent.type(within(form).getByRole("textbox", { name: /^Title/u }), "Ask basics");
    await userEvent.type(within(form).getByRole("textbox", { name: /^Id:/u }), "ask-basics");
    await userEvent.click(within(form).getByRole("button", { name: "Preview" }));
    const dialog = await screen.findByRole("dialog", { name: /^Make “Ask basics” a shared/u });
    await userEvent.click(within(dialog).getByRole("button", { name: "Share with 1 role" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    await vi.waitFor(() =>
      expect(screen.queryByRole("textbox", { name: "Rule ask: text" })).toBeNull(),
    );
    await pickRole("Orchestrator");
    await pickRole("Worker");
    // A part holding no draft opens closed after a role switch.
    expect(screen.queryByRole("list", { name: "Rules of Worker" })).toBeNull();
    await openPart("Worker");
    expect(await screen.findByRole("button", { name: "Edit rule ask" })).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "Rule ask: text" })).toBeNull();
  });

  it.each([
    { label: "roles", holdRoles: true },
    { label: "preview", holdRoles: false },
  ])("cancels a promotion waiting for $label", async ({ holdRoles }) => {
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Make shared…" }));
    const form = await screen.findByRole("dialog", { name: "Make part of “Worker” shared" });
    await userEvent.click(await within(form).findByRole("checkbox", { name: "ask" }));
    fireEvent.change(within(form).getByRole("textbox", { name: /^Title/u }), {
      target: { value: "Ask basics" },
    });
    fireEvent.change(within(form).getByRole("textbox", { name: /^Id:/u }), {
      target: { value: "ask-basics" },
    });

    const preflight = holdResponse();
    const priorReads = rolesReads();
    if (holdRoles) {
      rolesAnswer = async () => {
        await preflight.promise;
        return { roles };
      };
    } else {
      preview = async () => {
        await preflight.promise;
        return blastOf("worker", "ask");
      };
    }
    await userEvent.click(within(form).getByRole("button", { name: "Preview" }));
    await vi.waitFor(() =>
      holdRoles
        ? expect(rolesReads()).toBeGreaterThan(priorReads)
        : expect(previews()).toHaveLength(1),
    );
    await userEvent.click(within(form).getByRole("button", { name: "Cancel" }));
    await act(async () => preflight.release());
    await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));

    expect(previews()).toHaveLength(holdRoles ? 0 : 1);
    expect(screen.queryByRole("dialog", { name: /^Make “Ask basics” a shared/u })).toBeNull();
    expect(writes()).toHaveLength(0);
  });

  it("places a promoted part from the stacks read right before its preview, not the ones on screen", async () => {
    await pickRole("Worker");
    await openPart("Worker");
    await userEvent.click(await screen.findByRole("button", { name: "Make shared…" }));
    const form = await screen.findByRole("dialog", { name: "Make part of “Worker” shared" });
    await userEvent.click(await within(form).findByRole("checkbox", { name: "ask" }));
    await userEvent.type(within(form).getByRole("textbox", { name: /^Title/u }), "Ask basics");
    await userEvent.type(within(form).getByRole("textbox", { name: /^Id:/u }), "ask-basics");
    // Another tab takes Delivery basics out of the worker's stack while the form is open.
    roles = ROLES.roles.map((r) =>
      r.role === "worker"
        ? { ...r, revision: 1, stack: r.stack.filter((i) => i.part !== "delivery-basics") }
        : r,
    );
    await userEvent.click(within(form).getByRole("button", { name: "Preview" }));
    await screen.findByRole("dialog", { name: /^Make “Ask basics” a shared/u });
    expect(previews()[0]?.body).toMatchObject({
      change: { roles: [{ position: 5, role: "worker" }] },
    });
  });

  it("deletes a shared part the workspace made, through the confirm, and leaves for the overview", async () => {
    const made: PartSummaryV1 = {
      ...(PARTS.find((p) => p.id === "delegate-to-omp") as PartSummaryV1),
      id: "house-style",
      owner: "workspace",
      title: "House style",
      usedBy: [],
    };
    parts = [...PARTS, made];
    texts = {
      ...PART_TEXTS,
      "house-style": { ...(PART_TEXTS["delegate-to-omp"] as PartV1), part: made },
    };
    preview = () => ({ ...blastOf("house-style", "x"), roles: [] });
    written = () => {
      parts = PARTS;
      return answered("house-style");
    };
    const page = await pickShared("House style");
    expect(within(page).getByText("made here · revision 0")).toBeTruthy();
    await userEvent.click(within(page).getByRole("button", { name: "Delete the part" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete “House style”?" });
    expect(within(dialog).getByText("No role's prompt changes.")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Delete the part" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({ method: "DELETE", path: "/api/parts/house-style" });
    expect(await screen.findByRole("region", { name: "Used by" })).toBeTruthy();
  });

  it("drops the drafts of a part it deletes: a part made again under its id opens on its own text", async () => {
    const made: PartSummaryV1 = {
      ...(PARTS.find((p) => p.id === "delegate-to-omp") as PartSummaryV1),
      id: "house-style",
      owner: "workspace",
      title: "House style",
    };
    parts = [...PARTS, made];
    texts = {
      ...PART_TEXTS,
      "house-style": { ...(PART_TEXTS["delegate-to-omp"] as PartV1), part: made },
    };
    // The part is made again under its id as soon as it is deleted: the page stays on it.
    written = () => answered("house-style");
    const page = await pickShared("House style");
    await userEvent.click(
      await within(page).findByRole("button", { name: "Edit rule delegate-to-omp" }),
    );
    await userEvent.type(
      within(page).getByRole("textbox", { name: "Rule delegate-to-omp: text" }),
      " Draft.",
    );
    await userEvent.click(within(page).getByRole("button", { name: "Delete the part" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete “House style”?" });
    await userEvent.click(within(dialog).getByRole("button", { name: /^Delete/u }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    await vi.waitFor(() =>
      expect(
        within(page).queryByRole("textbox", { name: "Rule delegate-to-omp: text" }),
      ).toBeNull(),
    );
    expect(within(page).getByRole("button", { name: "Edit rule delegate-to-omp" })).toBeTruthy();
  });

  it("shows every part by role in the read-only Used by overview", async () => {
    const overview = await pickShared("Used by");
    const row = overview.querySelector('[data-part="delegate-to-omp"]') as HTMLElement;
    expect([...row.querySelectorAll("td")].map((td) => td.textContent)).toEqual([
      "2",
      "5",
      "·not read",
      "·not read",
      "2",
    ]);
    expect(within(overview).queryByRole("checkbox")).toBeNull();
    await userEvent.click(within(row).getByRole("button", { name: "Delegate to omp" }));
    expect(await screen.findByRole("region", { name: "Delegate to omp" })).toBeTruthy();
  });

  it("does not create or open a shared part after cancelling its role lookup", async () => {
    await userEvent.click(await screen.findByRole("button", { name: "New shared part" }));
    const form = await screen.findByRole("dialog", { name: "New shared part" });
    fireEvent.change(within(form).getByRole("textbox", { name: /^Id:/u }), {
      target: { value: "house-style" },
    });
    fireEvent.change(within(form).getByRole("textbox", { name: /^Title/u }), {
      target: { value: "House style" },
    });
    await userEvent.click(within(form).getByRole("checkbox", { name: "Worker" }));

    const lookup = holdResponse();
    const priorReads = rolesReads();
    rolesAnswer = async () => {
      await lookup.promise;
      return { roles };
    };
    await userEvent.click(within(form).getByRole("button", { name: "Create" }));
    await vi.waitFor(() => expect(rolesReads()).toBeGreaterThan(priorReads));
    await userEvent.click(within(form).getByRole("button", { name: "Cancel" }));
    await act(async () => lookup.release());
    await vi.waitFor(() => expect(queryClient.isMutating()).toBe(0));

    expect(writes()).toHaveLength(0);
    expect(screen.queryByRole("dialog", { name: "New shared part" })).toBeNull();
    expect(screen.queryByRole("region", { name: "House style" })).toBeNull();
  });

  it("creates an empty shared part for the roles picked and opens its page", async () => {
    written = (r) => {
      const made: PartSummaryV1 = {
        ...(PARTS.find((p) => p.id === "delegate-to-omp") as PartSummaryV1),
        id: "house-style",
        owner: "workspace",
        title: "House style",
      };
      parts = [...PARTS, made];
      texts = {
        ...PART_TEXTS,
        "house-style": { ...(PART_TEXTS["delegate-to-omp"] as PartV1), part: made },
      };
      return answered(r.params.id ?? "house-style");
    };
    await userEvent.click(await screen.findByRole("button", { name: "New shared part" }));
    const form = await screen.findByRole("dialog", { name: "New shared part" });
    const create = within(form).getByRole("button", { name: "Create" }) as HTMLButtonElement;
    await userEvent.type(within(form).getByRole("textbox", { name: /^Id:/u }), "merge");
    expect(within(form).getByText("A part `merge` exists already.")).toBeTruthy();
    expect(create.disabled).toBe(true);
    await userEvent.clear(within(form).getByRole("textbox", { name: /^Id:/u }));
    await userEvent.type(within(form).getByRole("textbox", { name: /^Id:/u }), "house-style");
    await userEvent.type(within(form).getByRole("textbox", { name: /^Title/u }), "House style");
    await userEvent.click(within(form).getByRole("checkbox", { name: "Worker" }));
    await userEvent.click(within(form).getByRole("radio", { name: /^Last/u }));
    await userEvent.click(within(form).getByRole("radio", { name: /^Prose/u }));
    await userEvent.click(create);
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: {
        id: "house-style",
        kind: "prose",
        roles: [{ position: 7, role: "worker" }],
        title: "House style",
      },
      path: "/api/parts",
    });
    expect(await screen.findByRole("region", { name: "House style" })).toBeTruthy();
  });

  it("scrolls the final prompt to the text a Read it names", async () => {
    const scrolled: Element[] = [];
    Reflect.set(Element.prototype, "scrollIntoView", function (this: Element) {
      scrolled.push(this);
    });
    const worker = await pickRole("Worker");
    await userEvent.click(
      within(worker).getByRole("button", {
        name: "Read “How to read this prompt” in the final prompt",
      }),
    );
    await vi.waitFor(() => expect(scrolled).toHaveLength(1));
    expect(scrolled[0]?.getAttribute("data-piece")).toBe("3");
    await userEvent.click(within(worker).getByRole("tab", { name: "Prompt" }));
    await userEvent.click(
      within(worker).getByRole("button", { name: "Read “Overlord's tools” in the final prompt" }),
    );
    await vi.waitFor(() => expect(scrolled).toHaveLength(2));
    expect((scrolled[1] as HTMLDetailsElement).open).toBe(true);
  });

  it("scrolls the final prompt again when the same Read it is asked twice", async () => {
    const scrolled: Element[] = [];
    Reflect.set(Element.prototype, "scrollIntoView", function (this: Element) {
      scrolled.push(this);
    });
    const worker = await pickRole("Worker");
    const readIt = () =>
      userEvent.click(
        within(worker).getByRole("button", {
          name: "Read “How to read this prompt” in the final prompt",
        }),
      );
    await readIt();
    await vi.waitFor(() => expect(scrolled).toHaveLength(1));
    await userEvent.click(within(worker).getByRole("tab", { name: "Prompt" }));
    await readIt();
    await vi.waitFor(() => expect(scrolled).toHaveLength(2));
    expect(scrolled[1]?.getAttribute("data-piece")).toBe("3");
  });

  it("scrolls nowhere when the Final prompt is opened again by hand after a Read it", async () => {
    const scrolled: Element[] = [];
    Reflect.set(Element.prototype, "scrollIntoView", function (this: Element) {
      scrolled.push(this);
    });
    const worker = await pickRole("Worker");
    await userEvent.click(
      within(worker).getByRole("button", {
        name: "Read “How to read this prompt” in the final prompt",
      }),
    );
    await vi.waitFor(() => expect(scrolled).toHaveLength(1));
    await userEvent.click(within(worker).getByRole("tab", { name: "Prompt" }));
    await userEvent.click(within(worker).getByRole("tab", { name: "Final prompt" }));
    expect(
      await within(worker).findByRole("region", { name: "Final prompt of the worker role" }),
    ).toBeTruthy();
    await pickRole("Orchestrator");
    expect(
      await screen.findByRole("region", { name: "Final prompt of the orchestrator role" }),
    ).toBeTruthy();
    expect(scrolled).toHaveLength(1);
  });
  it("draws a part's override the parser refuses above the roles, with its refusal and its editor", async () => {
    const overrides = await screen.findByRole("region", { name: "Overrides to fix" });
    expect(overrides.textContent).toContain("This override does not parse (line 3)");
    expect(within(overrides).getByRole("button", { name: "Edit Common prompt" })).toBeTruthy();
    const worker = await pickRole("Worker");
    expect(worker.textContent).not.toContain("does not parse");
  });

  it("lists a part the workspace no longer has as missing, and removes it from the stack at once", async () => {
    roles = ROLES_WITH_MISSING_PART.roles;
    stackPreview = () => ({ ...stackBlast("worker"), roles: [] });
    const worker = await pickRole("Worker");
    const readsBefore = rolesReads();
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
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(writes()[0]).toMatchObject({
      body: { confirm: { revision: 0, roles: ["worker"] }, includes },
      method: "PUT",
      path: "/api/roles/worker/stack",
    });
    await vi.waitFor(() => expect(rolesReads()).toBe(readsBefore + 1));
  });

  it("says why a missing part's removal is refused, writes nothing, and leaves the refusal with its role", async () => {
    roles = ROLES_WITH_MISSING_PART.roles;
    stackPreview = () => ({
      ...stackBlast("worker"),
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
    const orchestrator = await pickRole("Orchestrator");
    expect(within(orchestrator).queryByText("Not removed")).toBeNull();
    expect(within(orchestrator).queryByText(/reads part `merge` twice/u)).toBeNull();
  });
  it("refuses a stack change built over a stack that changed since, reads the roles again and writes nothing", async () => {
    stackPreview = () => ({ ...stackBlast("lead"), confirm: { revision: 5, roles: ["lead"] } });
    const page = await pickShared("Merge procedure");
    const readsBefore = rolesReads();
    const lead = page.querySelector('[data-role="lead"]') as HTMLElement;
    await userEvent.click(within(lead).getByRole("button", { name: "Include in Main session" }));
    expect(
      await within(page).findByText(
        /^This role's stack changed since it was read \(revision 0, now 5\)/u,
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(writes()).toEqual([]);
    await vi.waitFor(() => expect(rolesReads()).toBe(readsBefore + 1));
  });

  it("previews a refused stack write again, and refuses it when the stack moved meanwhile", async () => {
    let previewed = 0;
    stackPreview = () => {
      previewed += 1;
      return {
        ...stackBlast("lead"),
        confirm: { revision: previewed === 1 ? 0 : 1, roles: ["lead"] },
      };
    };
    stackWritten = () =>
      Response.json({ error: "the lead stack moved since the preview" }, { status: 409 });
    const page = await pickShared("Merge procedure");
    const lead = page.querySelector('[data-role="lead"]') as HTMLElement;
    await userEvent.click(within(lead).getByRole("button", { name: "Include in Main session" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Include “Merge procedure” in Main session?",
    });
    expect(within(dialog).queryByRole("textbox")).toBeNull();
    await userEvent.click(within(dialog).getByRole("button", { name: "Include in Main session" }));
    expect(
      await within(page).findByText(
        /^This role's stack changed since it was read \(revision 0, now 1\)/u,
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(previews()).toHaveLength(2);
    expect(writes()).toHaveLength(1);
  });
});
