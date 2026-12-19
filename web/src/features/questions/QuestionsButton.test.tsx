import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { QuestionsButton } from "./QuestionsButton";

const PROJECT = "/test/workspace";

const DEPLOY_FORM =
  "<form><p>Billing v2 is merged. Deploy it to production now?</p>" +
  '<fieldset><legend>Deploy</legend><label><input type="radio" name="go" value="now" checked> Now</label>' +
  '<label><input type="radio" name="go" value="tonight"> Tonight, after 22:00</label></fieldset></form>';
const KEY_FORM =
  '<form><p>Stripe\'s test key expired. Paste the new one?</p><label>Key <input name="key"></label></form>';

const HOUR = 3_600_000;
const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString();

/** Ann's one-tap ask (fixture), the main session's deploy ask two hours old, and its key ask two days old. */
const ASKING = {
  ...fixture,
  asks: [
    ...fixture.asks,
    {
      call: null,
      created: iso(2 * HOUR),
      html: DEPLOY_FORM,
      id: 2,
      session: "Lead",
      slug: null,
      urgent: null,
    },
    {
      call: null,
      created: iso(48 * HOUR),
      html: KEY_FORM,
      id: 3,
      session: "Lead",
      slug: null,
      urgent: null,
    },
  ],
};

const approval = (id: number, requester: string) => ({
  argv: ["merge", "admin", "ask", "--repo", "o/r", "--pr", "7"],
  decided: null,
  id,
  requested: iso(HOUR),
  requester,
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge is the user's yes",
  workspace: PROJECT,
});

let snapshot: unknown = ASKING;
let approvals: unknown[] = [];

beforeEach(() => {
  window.localStorage.clear();
  snapshot = ASKING;
  approvals = [];
  serve({
    "GET /api/approvals": () => ({ approvals }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/snapshot": () => snapshot,
    "POST /api/approvals/:id": ({ params }) => ({ id: Number(params.id), state: "approved" }),
    "POST /api/asks/:id/answer": ({ params }) => ({ id: Number(params.id), state: "answered" }),
  });
});

/** What the dock shows, for the tests to read: the active tab, and the Questions tab's place. */
function DockProbe() {
  const dock = useDock();
  const place = dock.readers.placeOf("questions");
  return (
    <output data-testid="dock">
      {dock.visible ? dock.active : "folded"}
      {place === null ? "" : ` ${place.view}`}
    </output>
  );
}

function renderButton() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <QuestionsButton />
        <DockProbe />
      </DockProvider>
    ),
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <RouterProvider
        router={createRouter({
          history: createMemoryHistory({ initialEntries: ["/"] }),
          routeTree: root,
        })}
      />
    </QueryClientProvider>,
  );
}

describe("the Questions button", () => {
  it("counts every session's open asks in the warn tone and names the count with the vocabulary's word", async () => {
    renderButton();
    const button = await screen.findByRole("button", { name: "3 asks waiting on you" });
    expect(button.className).toMatch(/\btext-warn\b/u);
    expect(button.textContent).toBe("3");
  });

  it("counts the approvals still waiting with the asks, and says items", async () => {
    approvals = [approval(7, "Ann")];
    renderButton();
    expect(await screen.findByRole("button", { name: "4 items waiting on you" })).toBeTruthy();
  });

  it("stays quiet with no count while nothing waits", async () => {
    snapshot = { ...fixture, asks: [] };
    renderButton();
    const button = await screen.findByRole("button", { name: "Questions" });
    expect(button.className).not.toMatch(/\btext-warn\b/u);
    expect(button.textContent).toBe("");
  });

  it("toggles the dock's Questions tab at its list: pressed it opens, pressed again it closes", async () => {
    renderButton();
    const button = await screen.findByRole("button", { name: "3 asks waiting on you" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    await userEvent.click(button);
    expect(screen.getByTestId("dock").textContent).toBe("questions list");
    expect(button.getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(button);
    expect(screen.getByTestId("dock").textContent).toBe("dashboard");
    expect(button.getAttribute("aria-pressed")).toBe("false");
  });
});
