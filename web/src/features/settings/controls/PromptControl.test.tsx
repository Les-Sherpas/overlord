import { client } from "@overlord/api/client/client.gen";
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import { sectionMeta } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Row } from "../Row";

type Prompt = NonNullable<SettingRow["prompt"]>;

const SHIPPED = "You are {{ KEY }}.\nYour lead is {{ LEAD }}.";

const prompt = (o: Partial<Prompt> = {}): Prompt => ({
  defaultChanged: false,
  kind: "template",
  overridden: false,
  placeholders: [
    { name: "KEY", what: "the workspace's key" },
    { name: "LEAD", what: "the lead's name" },
  ],
  required: ["KEY", "LEAD"],
  setTs: null,
  words: ["t_lead"],
  ...o,
});

const promptRow = (value: string, o: Partial<Prompt> = {}): SettingRow => ({
  applies: "live",
  changed: value !== SHIPPED,
  control: { k: "prompt" },
  default: SHIPPED,
  id: "prompt.worker",
  label: "Agent brief",
  note: "The brief every agent starts with.",
  prompt: prompt({ overridden: value !== SHIPPED, ...o }),
  part: "Task prompts",
  section: "Roles",
  set: ["prompt", "set", "--id", "worker", "--text", "{value}"],
  source: "s",
  unset: ["prompt", "unset", "--id", "worker"],
  value,
  visible: true,
});

type Call = { readonly method: string; readonly body: unknown };

let writes: Call[];
let refusal: string | null;

async function fakeOverlordd(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = new Request(input, init);
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname === "/api/settings") {
    const served: Settings = { rows: [], sections: sectionMeta("Roles") };
    return Response.json(served);
  }
  if (url.pathname === "/api/settings/prompt.worker") {
    const body = request.method === "PUT" ? await request.json() : null;
    writes.push({ body, method: request.method });
    if (refusal !== null) {
      return Response.json({ error: refusal }, { status: 409 });
    }
    return Response.json(promptRow(SHIPPED));
  }
  return Response.json({ error: "unexpected" }, { status: 404 });
}

function mount(row: SettingRow): void {
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <ul>
        <Row project="/perso/workspace" row={row} />
      </ul>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  writes = [];
  refusal = null;
  client.setConfig({ baseUrl: "http://workspace.test", fetch: fakeOverlordd });
});

afterEach(cleanup);

describe("the prompt editor", () => {
  it("saves the edited text as the override, whole, and only once it changed", async () => {
    const user = userEvent.setup();
    mount(promptRow(SHIPPED));
    expect(screen.getByText("Shipped default")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    const save = await screen.findByRole("button", { name: "Save" });
    expect(save.hasAttribute("disabled")).toBe(true);
    const field = screen.getByRole("textbox", { name: "Agent brief, the text that runs" });
    await user.type(field, "\nBe brief.");
    await user.click(save);
    await waitFor(() => expect(writes).toHaveLength(1));
    expect(writes[0]).toEqual({ body: { value: `${SHIPPED}\nBe brief.` }, method: "PUT" });
  });

  it("refuses a Save that drops a required placeholder, naming it", async () => {
    const user = userEvent.setup();
    mount(promptRow(SHIPPED));
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    const field = await screen.findByRole("textbox", { name: "Agent brief, the text that runs" });
    await user.clear(field);
    await user.type(field, "You are {{{{ KEY }}.");
    expect(screen.getByText(/Keep \{\{ LEAD \}\}/u)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(true);
    expect(writes).toEqual([]);
  });

  it("reverts an override only on the second click", async () => {
    const user = userEvent.setup();
    mount(promptRow("Mine: {{ KEY }} {{ LEAD }}"));
    expect(screen.getByText("Overridden")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    await user.click(await screen.findByRole("button", { name: "Revert to default" }));
    expect(writes).toEqual([]);
    await user.click(screen.getByRole("button", { name: "Drop the override" }));
    await waitFor(() => expect(writes).toEqual([{ body: null, method: "DELETE" }]));
  });

  it("starts from the shipped default when asked", async () => {
    const user = userEvent.setup();
    mount(promptRow("Mine: {{ KEY }} {{ LEAD }}"));
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    await user.click(await screen.findByRole("tab", { name: "Shipped default" }));
    await user.click(screen.getByRole("button", { name: "Start from the default" }));
    const field = screen.getByRole("textbox", { name: "Agent brief, the text that runs" });
    expect((field as HTMLTextAreaElement).value).toBe(SHIPPED);
  });

  it("keeps the text and the dialog open when the server refuses the write", async () => {
    const user = userEvent.setup();
    refusal = "unknown variable: NOPE";
    mount(promptRow(SHIPPED));
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    const field = await screen.findByRole("textbox", { name: "Agent brief, the text that runs" });
    await user.type(field, " {{{{ NOPE }}");
    await user.click(screen.getByRole("button", { name: "Save" }));
    const dialog = await screen.findByRole("dialog");
    await waitFor(() => expect(dialog.textContent).toContain("unknown variable: NOPE"));
    expect((field as HTMLTextAreaElement).value).toBe(`${SHIPPED} {{ NOPE }}`);
  });

  it("after Drop the override lands, opens again on the running text with no confirmation left", async () => {
    const user = userEvent.setup();
    mount(promptRow("Mine: {{ KEY }} {{ LEAD }}"));
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    await user.click(await screen.findByRole("tab", { name: "Shipped default" }));
    await user.click(screen.getByRole("button", { name: "Revert to default" }));
    await user.click(screen.getByRole("button", { name: "Drop the override" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    await screen.findByRole("dialog");
    expect(screen.queryByText("Your text is not kept.")).toBeNull();
    expect(screen.getByRole("tab", { name: "Your override" }).getAttribute("aria-selected")).toBe(
      "true",
    );
  });

  it("Cancel discards the edit: it opens again on the running tab with the stored text", async () => {
    const user = userEvent.setup();
    mount(promptRow(SHIPPED));
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    const field = await screen.findByRole("textbox", { name: "Agent brief, the text that runs" });
    await user.type(field, "\nBe brief.");
    await user.click(screen.getByRole("tab", { name: "Shipped default" }));
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await user.click(screen.getByRole("button", { name: "Edit Agent brief" }));
    const reopened = await screen.findByRole("textbox", {
      name: "Agent brief, the text that runs",
    });
    expect((reopened as HTMLTextAreaElement).value).toBe(SHIPPED);
    expect(writes).toEqual([]);
  });
});
