import type { RoleAccess, SettingRow } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { AccessControl } from "./AccessControl";

const PROJECT = "/perso/workspace";

const mcpRow = (value: string): SettingRow => ({
  applies: "restart",
  changed: false,
  control: { k: "access", kind: "mcp" },
  id: "sessions.mcp.worker",
  label: "MCP servers of the sessions",
  note: "",
  section: "Roles",
  set: ["config", "set"],
  source: "s",
  value,
  visible: true,
});

let writes: string[];

beforeEach(() => {
  writes = [];
  const roleAccess: RoleAccess = {
    servers: ["exa", "hindsight", "slack"],
    serversOff: [],
    sessions: [],
    skills: ["feature", "research", "lint-fix"],
    skillsOff: [],
    verbs: [],
    verbsError: null,
  };
  serve({
    "GET /api/role-access": (received) => {
      expect(received.query).toEqual({ project: PROJECT });
      return roleAccess;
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

  it("keeps the saved access when the last exception chip is removed", async () => {
    mount("-slack");
    await userEvent.click(await screen.findByRole("button", { name: "Remove slack" }));
    expect(writes).toEqual([]);
    expect(
      screen.getByText("Pick at least one server. The saved access still applies."),
    ).toBeTruthy();
    expect(screen.queryByText(/every server is allowed/u)).toBeNull();
  });

  it("preserves stored exceptions when editing a mixed filter's allowed names", async () => {
    mount("exa,-slack");
    expect(await screen.findByRole("button", { name: "Remove slack" })).toBeTruthy();
    await userEvent.click(screen.getByRole("combobox", { name: /allowed/u }));
    await userEvent.click(await screen.findByRole("option", { name: "hindsight" }));
    expect(writes).toEqual(["exa,hindsight,-slack"]);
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
