/**
 * The sign-in page a signed-out owner reaches, drawn by the real route tree in a memory router, with overlordd's auth
 * calls stubbed: who `meQuery` says is signed in, and `pasteCallback`. The `-` prefix keeps this file out of the route
 * tree.
 */

import type * as AuthModule from "@overlord/api/auth";
import { AuthRefused, pasteCallback } from "@overlord/api/auth";
import { notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  type AnyRouter,
  createMemoryHistory,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { routeTree } from "@/routeTree.gen";

const session = vi.hoisted(() => ({ signedIn: false }));

vi.mock("@overlord/api/auth", async (original) => {
  const real = await original<typeof AuthModule>();
  const { queryOptions } = await import("@tanstack/react-query");
  return {
    ...real,
    meQuery: queryOptions({
      queryFn: () => {
        if (!session.signedIn) {
          throw new real.SessionGone("no session");
        }
        return { csrf: "c", subject: "owner" };
      },
      queryKey: ["me-stub"],
      retry: false,
    }),
    pasteCallback: vi.fn(),
  };
});

function renderAt(path: string): AnyRouter {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const router = createRouter({
    context: { queryClient },
    history: createMemoryHistory({ initialEntries: [path] }),
    routeTree,
  });
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return router;
}

/** The dead page's address a phone is left on after Google. */
const CALLBACK = "http://127.0.0.1:7777/api/auth/google/callback?code=abc&state=xyz";

beforeEach(() => {
  session.signedIn = false;
  // The real paste adopts the session it answers with: `me` then reads signed in.
  vi.mocked(pasteCallback).mockImplementation(async () => {
    session.signedIn = true;
  });
  serve({
    // Signed in, the page left to draws inside the shell, whose reads these tests have no stake in.
    "GET /api/sessions": notFound,
    "GET /api/workspaces": notFound,
  });
});

describe("/login", () => {
  it("names itself in an h1 and signs in through Google, back to the page that sent it", async () => {
    renderAt("/login?redirect=%2Fsettings");
    const google = await screen.findByRole("link", { name: "Sign in with Google" });
    expect(screen.getByRole("heading", { level: 1, name: "Sign in" })).toBeTruthy();
    expect(google.getAttribute("href")).toBe("/api/auth/google/start?redirect=%2Fsettings");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("never hands Google a redirect off this origin", async () => {
    renderAt("/login?redirect=%2F%2Felsewhere.example");
    const google = await screen.findByRole("link", { name: "Sign in with Google" });
    expect(google.getAttribute("href")).toBe("/api/auth/google/start");
  });

  it.each([
    ["expired", /took too long or was already used/u],
    ["not-allowed", /isn't allowed to sign in/u],
    ["exchange", /Google didn't confirm the sign-in/u],
    ["made-up", /didn't complete/u],
  ])("explains the callback's ?error=%s beside the sign-in", async (slug, words) => {
    renderAt(`/login?error=${slug}`);
    expect((await screen.findByRole("alert")).textContent).toMatch(words);
    expect(screen.getByRole("link", { name: "Sign in with Google" })).toBeTruthy();
  });

  it("with an empty allowlist, says so and names the setting to fill", async () => {
    renderAt("/login?error=disabled");
    expect(
      await screen.findByRole("heading", { level: 1, name: "No one can sign in yet" }),
    ).toBeTruthy();
    expect(document.body.textContent).toMatch(/OVERLORD_AUTH_ALLOW.*overlordd\.json/u);
    expect(screen.getByRole("link", { name: "Sign in with Google" })).toBeTruthy();
  });

  it("without a Google client of its own, says sign-in is off and how to set the client", async () => {
    renderAt("/login?error=unconfigured");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Google sign-in is off" }),
    ).toBeTruthy();
    expect(document.body.textContent).toMatch(/Desktop app/u);
    expect(document.body.textContent).toMatch(
      /overlordd\.json.*OVERLORD_GOOGLE_CLIENT_ID.*OVERLORD_GOOGLE_CLIENT_SECRET/u,
    );
  });

  it("signed in, offers to continue to the page that sent it, or to sign in again", async () => {
    session.signedIn = true;
    renderAt("/login?redirect=%2Fsettings");
    expect(await screen.findByRole("heading", { level: 1, name: "You're signed in" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Continue" }).getAttribute("href")).toBe("/settings");
    expect(screen.getByRole("link", { name: "Sign in again" }).getAttribute("href")).toMatch(
      /fresh=true/u,
    );
  });

  it("signed in but asked for a fresh sign-in, offers Google again", async () => {
    session.signedIn = true;
    renderAt("/login?fresh=true&redirect=%2Fsettings");
    expect(await screen.findByRole("heading", { level: 1, name: "Sign in again" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Sign in with Google" }).getAttribute("href")).toBe(
      "/api/auth/google/start?redirect=%2Fsettings",
    );
  });
});

describe("/login from a phone or another computer", () => {
  it("keeps the paste field folded until asked, then signs in with the pasted address and leaves", async () => {
    const router = renderAt("/login");
    const reveal = await screen.findByRole("button", {
      name: "Signing in from a phone or another computer?",
    });
    expect(screen.queryByLabelText("Address of the page that didn't load")).toBeNull();
    await userEvent.click(reveal);
    const field = screen.getByLabelText("Address of the page that didn't load");
    expect(document.activeElement).toBe(field);
    await userEvent.type(field, ` ${CALLBACK} {Enter}`);
    await waitFor(() => expect(pasteCallback).toHaveBeenCalledWith(expect.anything(), CALLBACK));
    await waitFor(() => expect(router.state.location.pathname).toBe("/"));
  });

  it("shows a refused paste's advice and stays on the field", async () => {
    vi.mocked(pasteCallback).mockRejectedValueOnce(new AuthRefused(403, "expired"));
    const router = renderAt("/login");
    await userEvent.click(
      await screen.findByRole("button", { name: "Signing in from a phone or another computer?" }),
    );
    const field = screen.getByLabelText("Address of the page that didn't load");
    await userEvent.type(field, `${CALLBACK}{Enter}`);
    expect((await screen.findByRole("alert")).textContent).toMatch(/took too long/u);
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(router.state.location.pathname).toBe("/login");
  });
});

describe("a mangled link to the sign-in page", () => {
  it.each(["/login?fresh=1", "/login?redirect=123"])(
    "%s still shows the sign-in card, the param read as absent",
    async (path) => {
      renderAt(path);
      expect(await screen.findByRole("link", { name: "Sign in with Google" })).toBeTruthy();
      expect(screen.getByRole("heading", { level: 1, name: "Sign in" })).toBeTruthy();
    },
  );
});

describe("the sign-in card's brand", () => {
  it("names the product as the rail does: its prompt mark, then overlord", async () => {
    renderAt("/login");
    const brand = await screen.findByText("overlord");
    expect(brand.textContent).toBe("›_overlord");
  });
});
