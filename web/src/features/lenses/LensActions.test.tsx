import type { Lens } from "@overlord/api/lenses/query";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { LensActions, startingValues } from "./LensActions";

const LENS: Lens = {
  actions: [
    {
      id: "view",
      kind: "radio",
      label: "View",
      options: [
        { id: "bar", label: "Bars" },
        { id: "line", label: "Line" },
      ],
      value: null,
    },
    { checked: true, id: "log", kind: "checkbox", label: "Log scale" },
    { id: "bins", kind: "slider", label: "Bins", max: 50, min: 5, step: 5, value: 20 },
    { default: true, id: "apply", kind: "button", label: "Apply" },
  ],
  created_ts: 1,
  html: "<p>sales</p>",
  id: "sales",
  placement: "chat",
  question: null,
  script: null,
  session: "Lead",
  set_by: "Lead",
  set_ts: 1,
  template: null,
  title: "Sales",
};

let calls: Call[] = [];
let refuse = false;

beforeEach(() => {
  refuse = false;
  calls = serve({
    "POST /api/lenses/:id/act": () => {
      if (refuse) {
        throw new Error("bins 51 is out of range");
      }
      return { sent_to: "Lead" };
    },
  });
});

function renderActions() {
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { mutations: { retry: false } } })}
    >
      <LensActions lens={LENS} project="/test/workspace" />
    </QueryClientProvider>,
  );
}

describe("a lens's controls", () => {
  it("start at what the lens declares: its value, else its first option, its minimum, unchecked", () => {
    expect(startingValues(LENS.actions)).toEqual({ bins: 20, log: true, view: "bar" });
  });

  it("send every input with the button pressed, to the lens's act route", async () => {
    renderActions();
    await userEvent.click(screen.getByRole("radio", { name: "Line" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Log scale" }));
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() =>
      expect(calls.find((c) => c.method === "POST")).toMatchObject({
        body: { action: "apply", values: { bins: 20, log: false, view: "line" } },
        path: "/api/lenses/sales/act",
      }),
    );
    expect(await screen.findByText("Sent: Apply")).toBeTruthy();
  });

  it("say why a press was refused and stay usable", async () => {
    refuse = true;
    renderActions();
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    expect((await screen.findByRole("alert")).textContent).toContain("out of range");
    expect((screen.getByRole("button", { name: "Apply" }) as HTMLButtonElement).disabled).toBe(
      false,
    );
  });
});
