import { client } from "@overlord/api/client/client.gen";
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import { sectionMeta } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PartList } from "./PartList";

const schedule = (name: string, value: string, queues: string): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "text" },
  id: `cron.${name}`,
  label: name,
  note: `queues ${queues}`,
  section: "Automation",
  set: ["cron", "add"],
  source: "crons.schedule",
  value,
  visible: true,
});

const switchRow = (name: string, on: boolean): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "switch" },
  id: `cron.${name}.enabled`,
  label: `${name} enabled`,
  note: "off: overlordd skips it; on: it fires at its next slot",
  section: "Automation",
  source: "crons.enabled",
  toggle: { enabled: on, off: ["cron", "disable"], on: ["cron", "enable"] },
  value: on ? "on" : "off",
  visible: true,
});

const ROWS: SettingRow[] = [
  schedule("backup", "17 4 * * *", "backup.run"),
  switchRow("backup", true),
  schedule("digest", "0 9 * * 1-5", "digest.send"),
  switchRow("digest", false),
  schedule("boot", "0 9 * * mon", "boot.check"),
  switchRow("boot", true),
];

const SETTINGS: Settings = {
  rows: ROWS,
  sections: sectionMeta("Automation"),
};

type Call = { readonly method: string; readonly path: string; readonly body: unknown };

let calls: Call[] = [];
let refusal: string | null = null;

async function fakeOverlordd(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = new Request(input, init);
  const url = new URL(request.url);
  const body = request.method === "PUT" ? await request.json() : null;
  calls.push({ body, method: request.method, path: url.pathname });
  if (request.method === "GET") {
    return Response.json(SETTINGS);
  }
  if (refusal !== null) {
    return Response.json({ error: refusal }, { status: 409 });
  }
  const id = decodeURIComponent(url.pathname.split("/").at(-1) ?? "");
  return Response.json(ROWS.find((r) => r.id === id));
}

const writes = (): Call[] => calls.filter((c) => c.method !== "GET");

/** The list over `rows`, once the settings are read and every line has folded in its switch. */
async function mount(rows: readonly SettingRow[] = ROWS): Promise<void> {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <PartList project="/perso/workspace" quietAsk={false} shown={rows.map((row) => ({ row }))} />
    </QueryClientProvider>,
  );
  if (rows.some((row) => row.source === "crons.schedule")) {
    await waitFor(() => expect(screen.getAllByRole("switch")).toHaveLength(rows.length / 2));
  }
}

/** The line of a schedule: its `li`. */
function line(name: string): HTMLElement {
  const found = document.querySelector<HTMLElement>(`[data-setting="cron.${name}"]`);
  if (found === null) {
    throw new Error(`no line for ${name}`);
  }
  return found;
}

/** Opens the editor of `name`, the dialog it draws. */
async function edit(name: string): Promise<HTMLElement> {
  await userEvent.click(screen.getByRole("button", { name: `Edit schedule ${name}` }));
  return screen.findByRole("dialog");
}

beforeEach(() => {
  calls = [];
  refusal = null;
  // Tue 2026-12-08 12:00 in Paris; only Date is faked, so the page's own timers and the user's keystrokes run.
  vi.useFakeTimers({ now: Date.parse("2026-12-08T11:00:00Z"), toFake: ["Date"] });
  client.setConfig({ baseUrl: "http://workspace.test", fetch: fakeOverlordd });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("a schedule's line", () => {
  it("says the schedule in words, the expression in mono and the next two runs on the Paris clock", async () => {
    await mount();
    const backup = line("backup");
    expect(within(backup).getByText("Queues backup.run.")).toBeTruthy();
    expect(within(backup).getByText("Every day at 04:17")).toBeTruthy();
    expect(within(backup).getByText("17 4 * * *").tagName).toBe("CODE");
    expect(within(backup).getByText("Next tomorrow 04:17, then Thu 10 Dec, 04:17")).toBeTruthy();
    expect(within(line("digest")).getByText("Every weekday at 09:00")).toBeTruthy();
  });

  it("keeps the imminent run in the row and editor until its minute begins", async () => {
    vi.setSystemTime(Date.parse("2026-12-08T03:16:55Z"));
    await mount();
    const backup = within(line("backup"));
    const dialog = within(await edit("backup"));

    expect(backup.getByText(/^Next today 04:17,/u)).toBeTruthy();
    expect(dialog.getByText("Today 04:17")).toBeTruthy();

    vi.setSystemTime(Date.parse("2026-12-08T03:17:00Z"));
    expect(await backup.findByText(/^Next tomorrow 04:17,/u, {}, { timeout: 2_500 })).toBeTruthy();
    expect(dialog.getByText("Tomorrow 04:17")).toBeTruthy();
  });

  it("folds the switch row into the line: one switch, no separate row, none for an off schedule's next run", async () => {
    await mount();
    expect(screen.queryByText("backup enabled")).toBeNull();
    const on = await within(line("backup")).findByRole("switch", { name: "backup schedule on" });
    expect(on.getAttribute("aria-checked")).toBe("true");
    const digest = line("digest");
    const off = await within(digest).findByRole("switch", { name: "digest schedule on" });
    expect(off.getAttribute("aria-checked")).toBe("false");
    expect(within(digest).queryByText(/^Next /u)).toBeNull();
  });

  it("writes the switch through the schedule's switch row at once", async () => {
    await mount();
    await userEvent.click(await within(line("backup")).findByRole("switch"));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: { value: "off" }, method: "PUT", path: "/api/settings/cron.backup.enabled" },
      ]),
    );
  });

  it("shows a refused switch write as a fault under the line", async () => {
    refusal = "cron is busy";
    await mount();
    await userEvent.click(await within(line("backup")).findByRole("switch"));
    expect((await within(line("backup")).findByRole("alert")).textContent).toContain(
      "cron is busy",
    );
  });

  it("draws a switch row on its own when its schedule is not in the list", async () => {
    await mount([switchRow("backup", true)]);
    expect(screen.getByRole("switch", { name: "backup enabled" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Edit schedule/u })).toBeNull();
  });
});

describe("the schedule editor", () => {
  it("opens on the builder with the stored expression and offers no Save until something changes", async () => {
    await mount();
    const dialog = await edit("backup");
    expect(within(dialog).getByRole("tab", { name: "Guided", selected: true })).toBeTruthy();
    expect(within(dialog).getByText("Times are Europe/Paris.", { exact: false })).toBeTruthy();
    expect(within(dialog).getByRole("status").textContent).toBe("Every day at 04:17");
    expect(within(dialog).getAllByRole("listitem")).toHaveLength(5);
    await userEvent.click(within(dialog).getByRole("tab", { name: "Advanced" }));
    expect((within(dialog).getByLabelText("Cron expression") as HTMLInputElement).value).toBe(
      "17 4 * * *",
    );
    expect(within(dialog).getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(
      true,
    );
    await userEvent.type(within(dialog).getByLabelText("Cron expression"), "{Enter}");
    expect(writes()).toEqual([]);
  });

  it("rewrites the expression from the builder, shows it in Advanced, and saves it through the schedule's row", async () => {
    await mount();
    const dialog = await edit("backup");
    fireEvent.change(within(dialog).getByLabelText("Time of day"), { target: { value: "05:30" } });
    expect(within(dialog).getByRole("status").textContent).toBe("Every day at 05:30");
    await userEvent.click(within(dialog).getByRole("tab", { name: "Advanced" }));
    expect((within(dialog).getByLabelText("Cron expression") as HTMLInputElement).value).toBe(
      "30 5 * * *",
    );
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: { value: "30 5 * * *" }, method: "PUT", path: "/api/settings/cron.backup" },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("moves the builder when the expression is typed, and keeps Custom while its fields are edited", async () => {
    await mount();
    const dialog = await edit("backup");
    await userEvent.click(within(dialog).getByRole("tab", { name: "Advanced" }));
    const text = within(dialog).getByLabelText("Cron expression");
    await userEvent.clear(text);
    await userEvent.type(text, "*/45 * * * *");
    expect(within(dialog).getByRole("status").textContent).toBe("Every hour at :00 and :45");
    await userEvent.click(within(dialog).getByRole("tab", { name: "Guided" }));
    const step = within(dialog).getByRole<HTMLInputElement>("spinbutton", { name: "Minute step" });
    expect(step.value).toBe("45");
    expect(within(dialog).getByText("minutes from :00 each hour")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("combobox", { name: "Repeat" }));
    await userEvent.click(await screen.findByRole("option", { name: "Custom" }));
    expect(within(dialog).getByLabelText("Minute: how often")).toBeTruthy();
    expect(within(dialog).getByLabelText("Minute: every N minutes")).toBeTruthy();
  });

  it("keeps the days and the time of a weekly schedule, and keeps at least one day ticked", async () => {
    await mount();
    const dialog = await edit("digest");
    const days = within(dialog).getByRole("group", { name: "Days of the week" });
    await userEvent.click(within(days).getByRole("button", { name: "Wed" }));
    expect(within(dialog).getByRole("status").textContent).toBe(
      "Every Monday, Tuesday, Thursday and Friday at 09:00",
    );
    for (const day of ["Mon", "Tue", "Thu"]) {
      await userEvent.click(within(days).getByRole("button", { name: day }));
    }
    await userEvent.click(within(days).getByRole("button", { name: "Fri" }));
    expect(within(dialog).getByRole("status").textContent).toBe("Every Friday at 09:00");
  });

  it("changes the preset and keeps the time of day", async () => {
    await mount();
    const dialog = await edit("backup");
    await userEvent.click(within(dialog).getByRole("combobox", { name: "Repeat" }));
    await userEvent.click(await screen.findByRole("option", { name: "Monthly" }));
    expect(within(dialog).getByRole("status").textContent).toBe(
      "On the 1st of every month at 04:17",
    );
  });

  it("refuses an invalid expression beside the field, naming the problem, and writes nothing", async () => {
    await mount();
    const dialog = await edit("backup");
    await userEvent.click(within(dialog).getByRole("tab", { name: "Advanced" }));
    const text = within(dialog).getByLabelText("Cron expression");
    await userEvent.clear(text);
    await userEvent.type(text, "61 * * * *{Enter}");
    expect(text.getAttribute("aria-invalid")).toBe("true");
    expect(within(dialog).getByRole("status").textContent).toContain("Invalid value for minute");
    expect(within(dialog).queryByText("Next runs")).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(
      true,
    );
    await userEvent.clear(text);
    await userEvent.type(text, "* * * *");
    expect(within(dialog).getByRole("status").textContent).toContain("has 4 fields");
    expect(writes()).toEqual([]);
  });

  it("opens an expression the builder cannot show in Advanced, and says so in Builder", async () => {
    await mount();
    const dialog = await edit("boot");
    expect(within(dialog).getByRole("tab", { name: "Advanced", selected: true })).toBeTruthy();
    expect(within(dialog).getByRole("status").textContent).toBe("At 09:00, only on Monday");
    await userEvent.click(within(dialog).getByRole("tab", { name: "Guided" }));
    expect(within(dialog).getByText(/guided editor does not cover/u)).toBeTruthy();
  });

  it("shows the daemon's refusal and stays open", async () => {
    refusal = "schedule: no";
    await mount();
    const dialog = await edit("backup");
    fireEvent.change(within(dialog).getByLabelText("Time of day"), { target: { value: "05:30" } });
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect((await within(dialog).findByRole("alert")).textContent).toContain("schedule: no");
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("closes on Escape and on Cancel without writing, and opens fresh from the stored schedule", async () => {
    await mount();
    let dialog = await edit("backup");
    fireEvent.change(within(dialog).getByLabelText("Time of day"), { target: { value: "05:30" } });
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    dialog = await edit("backup");
    expect((within(dialog).getByLabelText("Time of day") as HTMLInputElement).value).toBe("04:17");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(writes()).toEqual([]);
  });

  it("says when no date matches the schedule", async () => {
    await mount();
    const dialog = await edit("backup");
    await userEvent.click(within(dialog).getByRole("tab", { name: "Advanced" }));
    const text = within(dialog).getByLabelText("Cron expression");
    await userEvent.clear(text);
    await userEvent.type(text, "0 0 31 2 *");
    expect(within(dialog).getByText("Never: no date matches this schedule.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Save" }).hasAttribute("disabled")).toBe(
      false,
    );
  });
});
