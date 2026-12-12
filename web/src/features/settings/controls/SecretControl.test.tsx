import { client } from "@overlord/api/client/client.gen";
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Row } from "../Row";
import { SecretControl } from "./SecretControl";

type Sealed = NonNullable<SettingRow["sealed"]>;
type KeyState = NonNullable<SettingRow["key"]>["state"];

/** Noon UTC on 2026-11-23, in seconds: the same day in any timezone. */
const NOV_23 = 1795435200;

const KEY_BLOCKED =
  "The key is missing or wrong, so nothing can read this value until the key is fixed.";

const keyRow = (state: KeyState): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "action", label: "Add a secret…" },
  id: "secret.key",
  key: { add: [], path: "/k", recipient: "age1…", state },
  label: "Key",
  note: "",
  section: "Secrets",
  source: "s",
  tab: "security",
  value: null,
  visible: true,
});

const secretRow = (o: Partial<Sealed>): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "secret" },
  id: "secret.perso.GITHUB_TOKEN",
  label: "GITHUB_TOKEN",
  note: "",
  sealed: {
    hint: null,
    lastReadTs: null,
    refs: true,
    rotatedBy: null,
    rotatedTs: null,
    scope: "perso",
    scopeWide: [],
    setTs: null,
    stored: false,
    usedBy: [{ active: true, applies: "live", consumer: "scout", note: "", via: "env" }],
    ...o,
  },
  section: "Secrets",
  source: "s",
  tab: "security",
  value: null,
  visible: true,
});

type Call = { readonly method: string; readonly path: string; readonly body: unknown };

/** What overlordd holds and answers: the settings read, the secret writes seen, and a refusal for the next one. */
let served: Settings;
let writes: Call[];
let refusal: string | null;

async function fakeOverlordd(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = new Request(input, init);
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname === "/api/settings") {
    return Response.json(served);
  }
  if (url.pathname.startsWith("/api/secrets/")) {
    const body = request.method === "PUT" ? await request.json() : null;
    writes.push({ body, method: request.method, path: url.pathname });
    if (refusal !== null) {
      return Response.json({ error: refusal }, { status: 409 });
    }
    const [scope = "", name = ""] = url.pathname.split("/").slice(-2);
    return Response.json({ name, scope, set: request.method === "PUT" });
  }
  return Response.json({ error: "unexpected" }, { status: 404 });
}

/** The rows drawn, the settings read holding them beside a key in `state`. */
function mount(rows: readonly SettingRow[], state: KeyState = "ok"): void {
  served = {
    rows: [keyRow(state), ...rows],
    sections: ["Secrets"],
    tabs: [{ groups: ["Secrets"], id: "security", label: "Security", lead: "" }],
  };
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <ul>
        {rows.map((row) => (
          <Row key={row.id} project="/perso/workspace" row={row} />
        ))}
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

describe("a sealed secret's state", () => {
  it("is red when stored but the key cannot open it for a running reader", async () => {
    mount([secretRow({ hint: "abcd", setTs: NOV_23, stored: true })], "mismatch");
    expect(await screen.findByText("set · can't be read")).toBeTruthy();
  });

  it("shows its mask while the key opens it, or while no running reader wants it", async () => {
    mount([
      secretRow({ hint: "abcd", setTs: NOV_23, stored: true }),
      {
        ...secretRow({ setTs: NOV_23, stored: true, usedBy: [] }),
        id: "secret.perso.OTHER",
        label: "OTHER",
      },
    ]);
    expect(await screen.findByText("set · ••••abcd")).toBeTruthy();
    expect(screen.getByText("set · ••••••••")).toBeTruthy();
  });

  it("keeps a stored mask when the key is wrong but its reader is off", async () => {
    mount(
      [
        secretRow({
          hint: "abcd",
          stored: true,
          usedBy: [{ active: false, applies: "live", consumer: "scout", note: "", via: "env" }],
        }),
      ],
      "missing",
    );
    await waitFor(() => expect(writes).toEqual([]));
    expect(screen.getByText("set · ••••abcd")).toBeTruthy();
    expect(screen.queryByText("set · can't be read")).toBeNull();
  });

  it("says who reads it and when it was set", async () => {
    mount([secretRow({ setTs: NOV_23, stored: true })]);
    expect(await screen.findByText("Used by scout in its environment")).toBeTruthy();
    expect(screen.getByText("Set 2026-11-23 · never read")).toBeTruthy();
  });

  it("is needed while unset and a running reader wants it", () => {
    mount([secretRow({})]);
    expect(screen.getByText("not set · needed")).toBeTruthy();
  });

  it("is plainly not set, with no readers or history line, when nothing that runs wants it", () => {
    mount([secretRow({ refs: false, usedBy: [] })]);
    const item = screen.getByText("not set").closest("[data-setting]");
    expect(item?.textContent).not.toMatch(/Used by|Nothing reads it|never read/u);
  });
});

describe("a secret row that holds no sealed value", () => {
  it("offers no action", () => {
    const { sealed: _none, ...bare } = secretRow({});
    const { container } = render(
      <QueryClientProvider client={new QueryClient()}>
        <SecretControl project="/perso/workspace" row={bare} />
      </QueryClientProvider>,
    );
    expect(container.textContent).toBe("");
  });
});

describe("a sealed secret's actions", () => {
  it("sets an unset value through its dialog, which says who reads it and when", async () => {
    mount([secretRow({})]);
    await userEvent.click(screen.getByRole("button", { name: "Set value…" }));
    const dialog = await screen.findByRole("dialog", { name: "Set GITHUB_TOKEN (personal)" });
    expect(within(dialog).getByText("Scout reads it at its next start.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Save" })).toHaveProperty("disabled", true);
    await userEvent.type(within(dialog).getByLabelText("Value"), "s3cret");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(writes).toEqual([
        { body: { value: "s3cret" }, method: "PUT", path: "/api/secrets/perso/GITHUB_TOKEN" },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("says in the dialog that a wrong key keeps the value unread", async () => {
    mount([secretRow({})], "mismatch");
    await userEvent.click(screen.getByRole("button", { name: "Set value…" }));
    const dialog = await screen.findByRole("dialog");
    await waitFor(() =>
      expect(
        within(dialog).getByText(`Scout reads it at its next start. ${KEY_BLOCKED}`),
      ).toBeTruthy(),
    );
  });

  it("rotates a stored value, keeps the dialog open on a refusal, and empties the field", async () => {
    mount([secretRow({ setTs: NOV_23, stored: true })]);
    await userEvent.click(screen.getByRole("button", { name: "Rotate value…" }));
    const dialog = await screen.findByRole("dialog", { name: "Rotate GITHUB_TOKEN (personal)" });
    refusal = "the key is gone";
    await userEvent.type(within(dialog).getByLabelText("Value"), "n3w");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "Not savedthe key is gone · Paste the value again to retry.",
    );
    expect(within(dialog).getByLabelText<HTMLInputElement>("Value").value).toBe("");
  });

  it("forgets a pasted value on Cancel: the dialog opens again empty, and nothing is written", async () => {
    mount([secretRow({})]);
    await userEvent.click(screen.getByRole("button", { name: "Set value…" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.type(within(dialog).getByLabelText("Value"), "s3cret");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "Set value…" }));
    const again = await screen.findByRole("dialog");
    expect(within(again).getByLabelText<HTMLInputElement>("Value").value).toBe("");
    expect(within(again).getByRole("button", { name: "Save" })).toHaveProperty("disabled", true);
    expect(writes).toEqual([]);
  });

  it("opens its dialog again with no old refusal once a refused value is abandoned", async () => {
    mount([secretRow({ setTs: NOV_23, stored: true })]);
    await userEvent.click(screen.getByRole("button", { name: "Rotate value…" }));
    const dialog = await screen.findByRole("dialog");
    refusal = "the key is gone";
    await userEvent.type(within(dialog).getByLabelText("Value"), "n3w");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await within(dialog).findByRole("alert");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "Rotate value…" }));
    expect(within(await screen.findByRole("dialog")).queryByRole("alert")).toBeNull();
  });

  it("opens its delete confirm again with no old refusal once a refused delete is cancelled", async () => {
    mount([secretRow({ setTs: NOV_23, stored: true })]);
    await userEvent.click(screen.getByRole("button", { name: "Delete…" }));
    const confirm = await screen.findByRole("alertdialog");
    refusal = "the key is gone";
    await userEvent.click(within(confirm).getByRole("button", { name: "Delete" }));
    expect((await within(confirm).findByRole("alert")).textContent).toBe(
      "Not deletedthe key is gone",
    );
    await userEvent.click(within(confirm).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "Delete…" }));
    expect(within(await screen.findByRole("alertdialog")).queryByRole("alert")).toBeNull();
  });

  it("deletes a stored value only after its confirm, which says who loses it", async () => {
    mount([secretRow({ setTs: NOV_23, stored: true })]);
    await userEvent.click(screen.getByRole("button", { name: "Delete…" }));
    const confirm = await screen.findByRole("alertdialog", {
      name: "Delete GITHUB_TOKEN (personal)",
    });
    expect(
      within(confirm).getByText("Scout loses it at its next start. Its history stays."),
    ).toBeTruthy();
    expect(writes).toEqual([]);
    await userEvent.click(within(confirm).getByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(writes).toEqual([
        { body: null, method: "DELETE", path: "/api/secrets/perso/GITHUB_TOKEN" },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  });
});

describe("the key row's Add a secret", () => {
  it("saves only under a valid name, and says when the key keeps it unread", async () => {
    mount([keyRow("missing")], "missing");
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    const dialog = await screen.findByRole("dialog", { name: "Add a secret" });
    expect(
      within(dialog).getByText(
        `The value is sealed to the key and stored; nothing shows it again. ${KEY_BLOCKED}`,
      ),
    ).toBeTruthy();
    const name = within(dialog).getByLabelText("Name");
    await userEvent.type(name, "ntfy");
    await userEvent.type(within(dialog).getByLabelText("Value"), "t0k");
    expect(name.getAttribute("aria-invalid")).toBe("true");
    expect(within(dialog).getByRole("button", { name: "Save" })).toHaveProperty("disabled", true);
    await userEvent.clear(name);
    await userEvent.type(name, "NTFY_TOKEN");
    expect(name.getAttribute("aria-invalid")).toBe("false");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(writes).toEqual([
        { body: { value: "t0k" }, method: "PUT", path: "/api/secrets/perso/NTFY_TOKEN" },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    expect(
      within(await screen.findByRole("dialog")).getByLabelText<HTMLInputElement>("Name").value,
    ).toBe("");
  });

  it("says only that the value is sealed while the key opens it", async () => {
    mount([keyRow("ok")]);
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    expect(
      within(await screen.findByRole("dialog")).getByText(
        "The value is sealed to the key and stored; nothing shows it again.",
      ),
    ).toBeTruthy();
  });

  it("forgets a pasted value on Cancel", async () => {
    mount([keyRow("ok")]);
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.type(within(dialog).getByLabelText("Value"), "t0k");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    expect(
      within(await screen.findByRole("dialog")).getByLabelText<HTMLInputElement>("Value").value,
    ).toBe("");
  });

  it("opens again with no old refusal once a refused secret is abandoned", async () => {
    mount([keyRow("ok")]);
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    const dialog = await screen.findByRole("dialog");
    refusal = "the key is gone";
    await userEvent.type(within(dialog).getByLabelText("Name"), "NTFY_TOKEN");
    await userEvent.type(within(dialog).getByLabelText("Value"), "t0k");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await within(dialog).findByRole("alert");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: "Add a secret…" }));
    expect(within(await screen.findByRole("dialog")).queryByRole("alert")).toBeNull();
  });
});
