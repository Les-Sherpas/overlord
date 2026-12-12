import type { RoleAccess, SettingRow } from "@overlord/api/client/types.gen";
import { type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { RoleAccessSummary } from "../RoleAccessSummary";
import { AccessControl } from "./AccessControl";

const PROJECT = "/perso/workspace";

const mcpRow = (value: string): SettingRow => ({
  applies: "restart",
  changed: false,
  control: { k: "access", kind: "mcp" },
  id: "sessions.mcp.worker",
  label: "MCP servers of the sessions",
  note: "",
  section: "Role access",
  set: ["config", "set"],
  source: "s",
  tab: "tools",
  value,
  visible: true,
});

const skillsRow: SettingRow = {
  ...mcpRow(""),
  control: { k: "access", kind: "skills" },
  id: "sessions.skills.worker",
  label: "Skills of the sessions",
};

let writes: string[];
/** What `GET /api/role-access` answers: the installed names and the running sessions. */
let roleAccess: RoleAccess;
/** How the Role access reads are answered instead of `roleAccess`, when set. */
let roleAccessAnswer: Handler | undefined;
let roleAccessReads: number;

beforeEach(() => {
  writes = [];
  roleAccessReads = 0;
  roleAccessAnswer = undefined;
  roleAccess = {
    servers: ["exa", "hindsight", "slack"],
    sessions: [],
    skills: ["feature", "research", "lint-fix"],
  };
  serve({
    "GET /api/role-access": (received) => {
      roleAccessReads += 1;
      expect(received.query).toEqual({ project: PROJECT });
      return roleAccessAnswer === undefined ? roleAccess : roleAccessAnswer(received);
    },
  });
});

afterEach(cleanup);

function withQueries(node: React.ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {node}
    </QueryClientProvider>
  );
}

function mount(value: string) {
  render(
    withQueries(
      <AccessControl
        disabled={false}
        kind="mcp"
        landed={0}
        project={PROJECT}
        reset={null}
        row={mcpRow(value)}
        write={(v) => writes.push(v)}
      />,
    ),
  );
}

describe("a role's MCP servers", () => {
  it("shows the allowed servers as chips and writes the list when one is picked or removed", async () => {
    mount("exa");
    expect(await screen.findByText("exa")).toBeTruthy();
    await userEvent.click(screen.getByRole("combobox", { name: /allowed/u }));
    await userEvent.click(await screen.findByRole("option", { name: "hindsight" }));
    expect(writes).toEqual(["exa,hindsight"]);
    await userEvent.keyboard("{Escape}");
    await userEvent.click(await screen.findByRole("button", { name: "Remove exa" }));
    expect(writes.at(-1)).toBe("hindsight");
  });

  it("adds what is typed when no server has the name", async () => {
    mount("exa");
    await userEvent.type(screen.getByRole("combobox", { name: /allowed/u }), "git-*");
    await userEvent.click(await screen.findByRole("option", { name: "Add “git-*”" }));
    expect(writes).toEqual(["exa,git-*"]);
  });

  it("writes an empty list for every server, and nothing for a mode with no name yet", async () => {
    mount("exa");
    await userEvent.click(screen.getByRole("combobox", { name: /which/u }));
    await userEvent.click(await screen.findByRole("option", { name: "Every server" }));
    expect(writes).toEqual([""]);
    cleanup();
    writes = [];
    mount("");
    await userEvent.click(screen.getByRole("combobox", { name: /which/u }));
    await userEvent.click(await screen.findByRole("option", { name: "Only the ones I pick" }));
    expect(writes).toEqual([]);
    expect(screen.getByText(/Pick at least one server/u)).toBeTruthy();
  });

  it("turns allowed names into denied ones when the mode changes", async () => {
    mount("exa,slack");
    await userEvent.click(screen.getByRole("combobox", { name: /which/u }));
    await userEvent.click(
      await screen.findByRole("option", { name: "Every one but the ones I pick" }),
    );
    expect(writes).toEqual(["-exa,-slack"]);
  });
});

describe("the summary of every role", () => {
  const sessionsRow = async () => {
    const header = await screen.findByRole("rowheader", { name: /^Sessions/u });
    return within(header.closest("tr") as HTMLElement);
  };

  it("says what each role starts with, against what is installed", async () => {
    render(
      withQueries(<RoleAccessSummary project={PROJECT} rows={[mcpRow("exa,gone"), skillsRow]} />),
    );
    const cells = await sessionsRow();
    expect(await cells.findByText("1 of 3 servers")).toBeTruthy();
    expect(cells.getByText(/Allowed.*exa, gone/u)).toBeTruthy();
    expect(cells.getByText(/Not installed.*gone/u)).toBeTruthy();
    expect(cells.getByText("All 3 skills")).toBeTruthy();
    expect(cells.queryByText(/Still on the access/u)).toBeNull();
  });

  it("names the running sessions of a role still on the access they started with", async () => {
    roleAccess = {
      ...roleAccess,
      sessions: [
        { current: false, name: "Ann", role: "worker" },
        { current: true, name: "Bob", role: "worker" },
        { current: false, name: "Lead", role: "lead" },
      ],
    };
    render(withQueries(<RoleAccessSummary project={PROJECT} rows={[mcpRow(""), skillsRow]} />));
    const cells = await sessionsRow();
    expect((await cells.findByText(/Still on the access they started with/u)).textContent).toBe(
      "Still on the access they started with: Ann. They get this one at their next start.",
    );
  });

  it("says why the installed names could not be read instead of reading forever, and reads them again on Try again", async () => {
    roleAccessAnswer = () => Response.json({ error: "mcp.json: not JSON" }, { status: 409 });
    render(withQueries(<RoleAccessSummary project={PROJECT} rows={[mcpRow("exa"), skillsRow]} />));
    expect(await screen.findByText(/could not be read: mcp.json: not JSON/u)).toBeTruthy();
    const cells = await sessionsRow();
    expect(cells.getAllByText("Not read")).toHaveLength(2);
    expect(cells.queryByText("Reading…")).toBeNull();
    roleAccessAnswer = undefined;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await cells.findByText("1 of 3 servers")).toBeTruthy();
    expect(screen.queryByText(/could not be read/u)).toBeNull();
    expect(roleAccessReads).toBe(2);
  });
});
