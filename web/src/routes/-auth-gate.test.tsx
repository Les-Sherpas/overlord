/**
 * The two pages a signed-out owner can reach, drawn by the real route tree in a memory router, with overlordd's passkey
 * calls stubbed: `signIn`, `register`, who `meQuery` says is signed in, and whether the enrollment is open. The `-` prefix keeps this file out of the
 * route tree.
 */

import type * as AuthModule from "@overlord/api/auth";
import { AuthRefused, AuthUnreadable, register, signIn } from "@overlord/api/auth";
import { notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, createRouter, RouterProvider } from "@tanstack/react-router";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { routeTree } from "@/routeTree.gen";
import { stubMatchMedia } from "@/test/matchMedia";

const session = vi.hoisted(() => ({ open: false, signedIn: false }));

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
    register: vi.fn(),
    signIn: vi.fn(),
  };
});

function renderAt(path: string): void {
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
}

beforeEach(() => {
  session.signedIn = false;
  session.open = false;
  vi.mocked(register).mockResolvedValue(undefined);
  vi.mocked(signIn).mockResolvedValue(undefined);
  serve({
    "GET /api/auth/enrollment": () => Response.json({ open: session.open }),
    // Signed in, `/enroll` draws inside the shell, whose reads these tests have no stake in.
    "GET /api/sessions": notFound,
    "GET /api/workspaces": notFound,
  });
});

/** A sign-in whose prompt stays up until the page aborts it, then fails with `error`. */
function failOnAbort(error: unknown) {
  // `Promise.withResolvers` is not in this project's `lib`.
  return (_client: unknown, request?: { readonly signal?: AbortSignal }) =>
    new Promise<void>((_resolve, reject) => {
      request?.signal?.addEventListener("abort", () => reject(error));
    });
}

describe("/login", () => {
  it("names itself in an h1 and signs in from the form", async () => {
    renderAt("/login");
    await userEvent.click(await screen.findByRole("button", { name: "Sign in with a passkey" }));
    expect(screen.getByRole("heading", { level: 1, name: "Sign in" })).toBeTruthy();
    await waitFor(() => expect(signIn).toHaveBeenCalledOnce());
  });

  it("reads a closed passkey prompt plainly, with no spec link", async () => {
    vi.mocked(signIn).mockRejectedValue(
      new DOMException("See: https://www.w3.org/TR/webauthn-2/", "NotAllowedError"),
    );
    renderAt("/login");
    await userEvent.click(await screen.findByRole("button", { name: "Sign in with a passkey" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toMatch(/No passkey was used/u);
    expect(alert.textContent).not.toMatch(/https?:/u);
  });

  it("keeps focus on the button while the passkey prompt is up, and lets it be cancelled", async () => {
    vi.mocked(signIn).mockImplementation(failOnAbort(new DOMException("aborted", "AbortError")));
    renderAt("/login");
    await userEvent.click(await screen.findByRole("button", { name: "Sign in with a passkey" }));
    const busy = await screen.findByRole("button", { name: "Waiting for your passkey…" });
    expect(busy.getAttribute("aria-disabled")).toBe("true");
    expect(document.activeElement).toBe(busy);
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await screen.findByRole("button", { name: "Sign in with a passkey" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("still shows overlordd's answer when it lands after Cancel, rather than calling it cancelled", async () => {
    vi.mocked(signIn).mockImplementation(failOnAbort(new AuthRefused(403, "unknown credential")));
    renderAt("/login");
    await userEvent.click(await screen.findByRole("button", { name: "Sign in with a passkey" }));
    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/isn't registered here/u);
  });

  it("with no passkey enrolled, offers the first passkey in place of a sign-in", async () => {
    session.open = true;
    renderAt("/login?redirect=%2Fsettings");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Create your first passkey" }),
    ).toBeTruthy();
    expect(screen.getByRole("link", { name: "Create a passkey" }).getAttribute("href")).toBe(
      "/enroll?redirect=%2Fsettings",
    );
    expect(screen.queryByRole("button", { name: "Sign in with a passkey" })).toBeNull();
    expect(signIn).not.toHaveBeenCalled();
  });

  it("signed in, offers to continue to the page that sent it, or to sign in again", async () => {
    session.signedIn = true;
    renderAt("/login?redirect=%2Fenroll");
    expect(await screen.findByRole("heading", { level: 1, name: "You're signed in" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Continue" }).getAttribute("href")).toBe("/enroll");
    expect(screen.getByRole("link", { name: "Sign in again" }).getAttribute("href")).toMatch(
      /fresh=true/u,
    );
  });

  it("signed in but asked for a fresh sign-in, signs in again and goes back", async () => {
    session.signedIn = true;
    renderAt("/login?fresh=true&redirect=%2Fenroll");
    expect(await screen.findByRole("heading", { level: 1, name: "Sign in again" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Sign in with a passkey" }));
    await waitFor(() => expect(signIn).toHaveBeenCalledOnce());
  });
});

describe("a mangled link to the sign-in pages", () => {
  it.each(["/login?fresh=1", "/login?redirect=123"])(
    "%s still shows the sign-in card, the param read as absent",
    async (path) => {
      renderAt(path);
      expect(await screen.findByRole("button", { name: "Sign in with a passkey" })).toBeTruthy();
      expect(screen.getByRole("heading", { level: 1, name: "Sign in" })).toBeTruthy();
    },
  );

  it("/enroll?redirect=123 still shows the enrollment card", async () => {
    session.open = true;
    renderAt("/enroll?redirect=123");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Create your first passkey" }),
    ).toBeTruthy();
  });
});

describe("the sign-in card's brand", () => {
  it("names the product as the rail does: its prompt mark, then overlord", async () => {
    renderAt("/login");
    const brand = await screen.findByText("overlord");
    expect(brand.textContent).toBe("›_overlord");
  });
});

describe("/login passkey autofill", () => {
  beforeEach(() => {
    vi.stubGlobal("PublicKeyCredential", { isConditionalMediationAvailable: async () => true });
    serve({
      "GET /api/auth/enrollment": () => Response.json({ open: false }),
      // The autofill's challenge: these tests look only at the field it hangs on.
      "POST /api/auth/login/options": notFound,
    });
  });

  it("on a desk, focuses the Passkey field so its suggestions open at once", async () => {
    stubMatchMedia(true);
    renderAt("/login");
    const field = await screen.findByLabelText("Passkey");
    await waitFor(() => expect(document.activeElement).toBe(field));
  });

  it("on a phone, leaves the Passkey field for a tap", async () => {
    stubMatchMedia(false);
    renderAt("/login");
    const field = await screen.findByLabelText("Passkey");
    expect(document.activeElement).not.toBe(field);
  });

  it("never takes the focus from another element", async () => {
    stubMatchMedia(true);
    const other = document.createElement("input");
    document.body.append(other);
    other.focus();
    renderAt("/login");
    await screen.findByLabelText("Passkey");
    expect(document.activeElement).toBe(other);
    other.remove();
  });
});

describe("/enroll", () => {
  beforeEach(() => {
    session.open = true;
  });

  it("signed out: Enter in the token field registers with it, and the sign-in waits for its own click", async () => {
    renderAt("/enroll");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Create your first passkey" }),
    ).toBeTruthy();
    await userEvent.type(screen.getByLabelText("Setup token"), " abc123 {Enter}");
    await waitFor(() => expect(register).toHaveBeenCalledWith("abc123", expect.anything()));
    const saved = await screen.findByRole("heading", { level: 1, name: "Passkey saved" });
    expect(document.activeElement).toBe(saved);
    expect(screen.getByRole("button", { name: "Sign in with it" })).toBeTruthy();
    expect(signIn).not.toHaveBeenCalled();
  });

  it("after the save, a closed sign-in prompt says the passkey is saved here", async () => {
    vi.mocked(signIn).mockRejectedValue(new DOMException("closed", "NotAllowedError"));
    renderAt("/enroll");
    await userEvent.type(await screen.findByLabelText("Setup token"), "abc123{Enter}");
    await userEvent.click(await screen.findByRole("button", { name: "Sign in with it" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/saved here/u);
  });

  it("marks the token field when overlordd refuses the token, and only then", async () => {
    vi.mocked(register).mockRejectedValueOnce(
      new AuthRefused(403, "the enrollment token is missing or wrong"),
    );
    renderAt("/enroll");
    const field = await screen.findByLabelText("Setup token");
    await userEvent.type(field, "wrong{Enter}");
    await screen.findByRole("alert");
    expect(field.getAttribute("aria-invalid")).toBe("true");

    vi.mocked(register).mockRejectedValueOnce(new AuthRefused(403, "origin mismatch"));
    await userEvent.click(screen.getByRole("button", { name: "Create a passkey again" }));
    await waitFor(() => expect(register).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(field.getAttribute("aria-invalid")).toBeNull());
  });

  it("signed out on an enrolled workspace: one way forward, a sign-in, in place of the form", async () => {
    vi.mocked(register).mockRejectedValueOnce(new AuthRefused(401, "no session"));
    renderAt("/enroll");
    await userEvent.type(await screen.findByLabelText("Setup token"), "abc{Enter}");
    const heading = await screen.findByRole("heading", {
      level: 1,
      name: "Sign in to add a passkey",
    });
    expect(document.activeElement).toBe(heading);
    expect(screen.queryByLabelText("Setup token")).toBeNull();
    expect(screen.getAllByRole("link", { name: "Sign in" })).toHaveLength(1);
  });

  it("signed out on an Overlord that has a passkey: asks for the sign-in up front", async () => {
    session.open = false;
    renderAt("/enroll");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Sign in to add a passkey" }),
    ).toBeTruthy();
    expect(screen.queryByLabelText("Setup token")).toBeNull();
  });

  it("a save whose answer can't be read offers the sign-in, never a raw schema report", async () => {
    vi.mocked(register).mockRejectedValueOnce(new AuthUnreadable(true));
    renderAt("/enroll");
    await userEvent.type(await screen.findByLabelText("Setup token"), "abc{Enter}");
    expect(
      await screen.findByRole("heading", { level: 1, name: "Your passkey may be saved" }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Sign in with it" })).toBeTruthy();
  });

  it("signed in: adds a passkey with no token field and no second sign-in", async () => {
    session.signedIn = true;
    renderAt("/enroll");
    const add = await screen.findByRole("button", { name: "Add a passkey" });
    expect(screen.getByRole("heading", { level: 1, name: "Add a passkey" })).toBeTruthy();
    expect(screen.queryByLabelText("Setup token")).toBeNull();
    await userEvent.click(add);
    await waitFor(() => expect(register).toHaveBeenCalledWith(null, expect.anything()));
    expect(signIn).not.toHaveBeenCalled();
  });

  it("signed in with a stale sign-in: the action becomes a fresh sign-in that comes back here", async () => {
    session.signedIn = true;
    vi.mocked(register).mockRejectedValueOnce(
      new AuthRefused(403, "log in again before adding a passkey"),
    );
    renderAt("/enroll");
    await userEvent.click(await screen.findByRole("button", { name: "Add a passkey" }));
    const again = await screen.findByRole("link", { name: "Sign in again" });
    expect(again.getAttribute("href")).toMatch(/^\/login\?.*fresh=true/u);
    expect(again.getAttribute("href")).toMatch(/redirect=%2Fenroll/u);
    expect(screen.queryByRole("button", { name: /again/u })).toBeNull();
  });
});
