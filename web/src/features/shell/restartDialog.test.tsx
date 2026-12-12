import type { RestartStatus } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { RestartDialog } from "./RestartDialog";

const TIMING = { pollMs: 10, timeoutMs: 300 };
const OLD_RUN = 1_800_000_000;
const NEW_RUN = 1_800_000_090;

/** What `GET /api/restart` answers now: a run's start, a refusal, or a closed port (null). */
let answering: RestartStatus | null = null;
/** What `POST /api/restart` answers: 202 with the run that goes down, or a refusal's body. */
let postAnswer: () => Response = () =>
  Response.json({ started_ts: OLD_RUN, refusal: null }, { status: 202 });
let calls: Call[] = [];

function Host() {
  const [open, setOpen] = useState(true);
  return (
    <>
      <RestartDialog onOpenChange={setOpen} open={open} timing={TIMING} />
      <p>{open ? "dialog open" : "dialog closed"}</p>
    </>
  );
}

function renderDialog(): void {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <Host />
    </QueryClientProvider>,
  );
}

const posted = (): Call[] => calls.filter((c) => c.method === "POST" && c.path === "/api/restart");

beforeEach(() => {
  answering = { refusal: null, started_ts: OLD_RUN };
  postAnswer = () => Response.json({ refusal: null, started_ts: OLD_RUN }, { status: 202 });
  calls = serve({
    "GET /api/restart": () => {
      if (answering === null) {
        throw new TypeError("Failed to fetch");
      }
      return answering;
    },
    "POST /api/restart": () => postAnswer(),
  });
});

afterEach(cleanup);

describe("the restart confirmation", () => {
  it("says what a restart does and focuses Cancel, so Enter restarts nothing", async () => {
    const user = userEvent.setup();
    renderDialog();
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog.textContent).toContain("resumes on its stored launch spec");
    expect(dialog.textContent).toContain("disconnects for a few seconds");
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("button", { name: "Cancel" })),
    );
    await user.keyboard("{Enter}");
    await waitFor(() => expect(screen.getByText("dialog closed")).toBeTruthy());
    expect(posted()).toEqual([]);
  });

  it("closes on Escape without restarting", async () => {
    const user = userEvent.setup();
    renderDialog();
    await screen.findByRole("alertdialog");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.getByText("dialog closed")).toBeTruthy());
    expect(posted()).toEqual([]);
  });

  it("restarts on the confirm button, shows Restarting… and closes once a later run answers", async () => {
    const user = userEvent.setup();
    renderDialog();
    await screen.findByRole("alertdialog");
    await user.click(screen.getByRole("button", { name: "Restart overlord" }));
    expect(await screen.findByRole("button", { name: "Restarting…" })).toBeTruthy();
    expect(posted()).toHaveLength(1);
    // The old run still answers, then none does, then the new one.
    answering = null;
    const polled = calls.filter((c) => c.method === "GET").length;
    await waitFor(() =>
      expect(calls.filter((c) => c.method === "GET").length).toBeGreaterThan(polled + 2),
    );
    expect(screen.getByRole("button", { name: "Restarting…" })).toBeTruthy();
    answering = { refusal: null, started_ts: NEW_RUN };
    await waitFor(() => expect(screen.getByText("dialog closed")).toBeTruthy());
  });

  it("cannot be dismissed with Escape while overlordd is coming back", async () => {
    const user = userEvent.setup();
    renderDialog();
    await screen.findByRole("alertdialog");
    await user.click(screen.getByRole("button", { name: "Restart overlord" }));
    await screen.findByRole("button", { name: "Restarting…" });
    await user.keyboard("{Escape}");
    expect(screen.getByText("dialog open")).toBeTruthy();
  });

  it("says no overlord came back after the timeout and keeps waiting on request", async () => {
    const user = userEvent.setup();
    renderDialog();
    await screen.findByRole("alertdialog");
    await user.click(screen.getByRole("button", { name: "Restart overlord" }));
    answering = null;
    expect(await screen.findByText("overlord did not come back")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Keep waiting" }));
    expect(await screen.findByRole("button", { name: "Restarting…" })).toBeTruthy();
    answering = { refusal: null, started_ts: NEW_RUN };
    await waitFor(() => expect(screen.getByText("dialog closed")).toBeTruthy());
  });

  it("shows overlordd's refusal and offers no restart while an upgrade runs", async () => {
    answering = {
      refusal:
        "an upgrade to 0.4.0 is running and restarts overlord itself; restart once it is done",
      started_ts: OLD_RUN,
    };
    renderDialog();
    expect((await screen.findByRole("alert")).textContent).toContain("upgrade to 0.4.0 is running");
    expect(
      (screen.getByRole("button", { name: "Restart overlord" }) as HTMLButtonElement).disabled,
    ).toBe(true);
    expect(posted()).toEqual([]);
  });

  it("shows a refusal the request drew and stays on the confirmation", async () => {
    const user = userEvent.setup();
    postAnswer = () =>
      Response.json(
        { error: "only the user's session restarts overlord from the web app" },
        { status: 409 },
      );
    renderDialog();
    await screen.findByRole("alertdialog");
    await user.click(screen.getByRole("button", { name: "Restart overlord" }));
    expect((await screen.findByRole("alert")).textContent).toContain("only the user's session");
    expect(screen.getByText("dialog open")).toBeTruthy();
  });
});
