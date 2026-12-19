import type { EgressAccess as Access } from "@overlord/api/egress/query";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { EgressAccess } from "./EgressAccess";

const ACCESS: Access = {
  hosts: [
    {
      bytes: 2048,
      calls: 3,
      host: "api.openweathermap.org",
      last: "2026-12-19T10:00:00Z",
      last_status: 200,
      revoked: false,
    },
    {
      bytes: 0,
      calls: 1,
      host: "tracker.example.com",
      last: "2026-12-19T09:00:00Z",
      last_status: null,
      revoked: true,
    },
  ],
  secrets: [
    {
      approval: null,
      decided: "2026-12-19T09:30:00Z",
      host: "api.openweathermap.org",
      placement: "query appid",
      ref: "op://Private/OpenWeather/credential",
      state: "granted",
    },
  ],
};

function mount(access: Access) {
  const calls = serve({
    "DELETE /api/egress/secrets": () => ACCESS,
    "GET /api/egress": () => access,
    "PUT /api/egress/hosts": () => ACCESS,
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <EgressAccess owner="lens:weather" project="/w" />
    </QueryClientProvider>,
  );
  return calls;
}

afterEach(() => cleanup());

describe("a lens's network access", () => {
  it("lists the hosts it called and the secrets it holds, folded under Network", async () => {
    mount(ACCESS);
    await userEvent.click(await screen.findByRole("button", { name: /Network/u }));
    expect(await screen.findByText("api.openweathermap.org")).toBeTruthy();
    expect(screen.getByText(/3 calls · 200/u)).toBeTruthy();
    expect(screen.getByText("op://Private/OpenWeather/credential")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Allow tracker.example.com again" })).toBeTruthy();
  });

  it("revokes a host and removes a secret, for this owner and workspace", async () => {
    const calls = mount(ACCESS);
    await userEvent.click(await screen.findByRole("button", { name: /Network/u }));
    await userEvent.click(
      await screen.findByRole("button", { name: "Revoke api.openweathermap.org" }),
    );
    await waitFor(() => expect(calls.some((c) => c.method === "PUT")).toBe(true));
    await userEvent.click(
      screen.getByRole("button", {
        name: "Remove op://Private/OpenWeather/credential for api.openweathermap.org",
      }),
    );
    await waitFor(() => expect(calls.some((c) => c.method === "DELETE")).toBe(true));
    expect(calls.find((c) => c.method === "PUT")).toMatchObject({
      body: { revoked: true },
      query: { host: "api.openweathermap.org", owner: "lens:weather", project: "/w" },
    });
    expect(calls.find((c) => c.method === "DELETE")?.query).toEqual({
      host: "api.openweathermap.org",
      owner: "lens:weather",
      project: "/w",
      ref: "op://Private/OpenWeather/credential",
    });
  });

  it("draws nothing for a lens that never fetched", async () => {
    const calls = mount({ hosts: [], secrets: [] });
    await waitFor(() => expect(calls.length).toBe(1));
    expect(screen.queryByRole("button", { name: /Network/u })).toBeNull();
  });
});
