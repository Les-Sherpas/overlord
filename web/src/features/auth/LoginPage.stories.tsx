import type { Meta, StoryObj } from "@storybook/react-vite";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { useState } from "react";
import { LoginPage } from "./LoginPage";

/** The `/login` route as the app declares it, opened at `url`: the page reads its search through it. */
function AtLogin({ url }: { readonly url: string }) {
  const [router] = useState(() => {
    const root = createRootRoute();
    const login = createRoute({
      component: LoginPage,
      getParentRoute: () => root,
      path: "/login",
      validateSearch: (search: Record<string, unknown>) => search,
    });
    return createRouter({
      history: createMemoryHistory({ initialEntries: [url] }),
      routeTree: root.addChildren([login]),
    });
  });
  return <RouterProvider router={router} />;
}

const SIGNED_OUT = { body: { error: "no session" }, status: 401 };

const meta = {
  title: "Pages/Auth/LoginPage",
  component: LoginPage,
  parameters: { api: { "GET /api/auth/me": SIGNED_OUT }, layout: "fullscreen" },
  render: () => <AtLogin url="/login" />,
} satisfies Meta<typeof LoginPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Signed out: Google, and the pasted callback for a browser the redirect cannot reach. */
export const SignedOut: Story = {};

/** The same in the dark. */
export const Dark: Story = { globals: { theme: "dark" } };

/** Google's callback refused the account. */
export const Refused: Story = { render: () => <AtLogin url="/login?error=not-allowed" /> };

/** This browser already has a session. */
export const SignedIn: Story = {
  parameters: {
    api: { "GET /api/auth/me": { csrf: "c", subject: "owner@example.com" } },
  },
};

/** On a phone. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };
