/**
 * Every story's world: the generated client's fetch answering from the story's own fixtures (`parameters.api`), a fresh
 * query cache (`parameters.seed` may put a query in a state before the story draws), and a memory router at
 * `parameters.route`, so `Link`, `useNavigate` and the queries work as on the page while nothing reaches overlordd.
 */

import { client } from "@overlord/api/client/client.gen";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import { currentLanguage } from "@overlord/core/i18n/language";
import { VOCAB_FR } from "@overlord/core/i18n/vocabFr";
import { Ctx } from "@overlord/core/panel/context";
import type { Decorator } from "@storybook/react-vite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { fn } from "storybook/test";
import { SidebarProvider } from "@/components/ui/sidebar";

/** The instant pure components are drawn at, so a story's times never drift. */
export const NOW: number = Date.parse("2026-11-27T09:00:00Z");

/** A fixture answer, when it is not a 200 with the value as its body. */
type Answer = { readonly status: number; readonly body: unknown };

/** A fixture overlordd never answers: the story draws the state before the answer. */
export const NEVER_ANSWERED = Symbol("never answered");

/** A story's fixtures, by `METHOD /path` (`"GET /api/upgrade"`): a body answered 200, an `Answer`, or `NEVER_ANSWERED`. */
export type Api = Readonly<Record<string, unknown>>;

const BASE = "http://storybook.test";

function isAnswer(value: unknown): value is Answer {
  return (
    typeof value === "object" &&
    value !== null &&
    "status" in value &&
    "body" in value &&
    typeof value.status === "number"
  );
}

/** The vocabulary's French defaults, as overlordd answers them to a French panel. */
export function frenchVocab(): Vocab {
  return Object.fromEntries(
    Object.entries(VOCAB_FR).map(([id, text]) => {
      const [one = id, many = `${one}s`] = text.split("|");
      return [id, { many, one }];
    }),
  );
}

/**
 * A fixture as overlordd answers it in the toolbar's language: a French panel's snapshot carries `language: "fr"` and
 * the French default words, the fixture's own English defaults standing in for none of them.
 */
function inLanguage(route: string, body: unknown): unknown {
  if (
    route !== "GET /api/snapshot" ||
    currentLanguage() !== "fr" ||
    typeof body !== "object" ||
    body === null
  ) {
    return body;
  }
  return { ...body, language: "fr", vocab: frenchVocab() };
}

/** Answers from `api`; any other request gets a 404 naming it, so a missing fixture shows and never goes out. */
function fakeFetch(api: Api): typeof fetch {
  return async (input, init) => {
    const request = new Request(input, init);
    const route = `${request.method} ${new URL(request.url).pathname}`;
    const hit = api[route];
    if (hit === undefined) {
      return Response.json({ error: `no fixture for ${route}` }, { status: 404 });
    }
    if (hit === NEVER_ANSWERED) {
      return new Promise<Response>(() => undefined);
    }
    return isAnswer(hit)
      ? Response.json(inLanguage(route, hit.body), { status: hit.status })
      : Response.json(inLanguage(route, hit));
  };
}

/**
 * The story's world, built once per mount: the client answers from this story's fixtures, then a fresh cache and a
 * memory router whose root route draws the story. The client is one instance, so a docs page drawing several such
 * stories at once draws each in its own iframe (`parameters.docs.story.inline = false` on their meta).
 */
function AppWorld({
  story,
  api,
  route,
  seed,
}: {
  readonly story: () => ReactNode;
  readonly api: Api;
  readonly route: string;
  readonly seed: Seed | undefined;
}) {
  const [world] = useState(() => {
    client.setConfig({ baseUrl: BASE, fetch: fakeFetch(api) });
    const queryClient = new QueryClient({
      defaultOptions: {
        queries: { refetchOnWindowFocus: false, retry: false, retryOnMount: false },
      },
    });
    seed?.(queryClient);
    const router = createRouter({
      history: createMemoryHistory({ initialEntries: [route] }),
      routeTree: createRootRoute({ component: story }),
    });
    return { queryClient, router };
  });
  return (
    <QueryClientProvider client={world.queryClient}>
      <RouterProvider router={world.router} />
    </QueryClientProvider>
  );
}

/** A query state a story starts from, put in the fresh cache before the story draws. */
type Seed = (queryClient: QueryClient) => void;

/** What `withApp` reads of a story's parameters: its fixtures, the route it opens at, and the state it starts from. */
type AppParameters = { readonly api: Api; readonly route: string; readonly seed: Seed | undefined };

function isApi(value: unknown): value is Api {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isSeed(value: unknown): value is Seed {
  return typeof value === "function";
}

/**
 * Storybook types parameters as `any`: each one `withApp` reads is checked once here, so only a value of the right kind
 * reaches the world, and any other reads as unset.
 */
function appParameters(parameters: Readonly<Record<string, unknown>>): AppParameters {
  const { api, route, seed } = parameters;
  return {
    api: isApi(api) ? api : {},
    route: typeof route === "string" ? route : "/",
    seed: isSeed(seed) ? seed : undefined,
  };
}

export const withApp: Decorator = (Story, { parameters }) => {
  const { api, route, seed } = appParameters(parameters);
  return <AppWorld api={api} route={route} seed={seed} story={() => <Story />} />;
};

/** A page as the shell draws it: inside the sidebar's provider (its phone menu button reads it), the full width. */
export const withPage: Decorator = (Story) => (
  <SidebarProvider className="min-h-0 p-4">
    <div className="flex min-w-0 flex-1 flex-col">
      <Story />
    </div>
  </SidebarProvider>
);

/** A workspace section as the panel draws it: its context (`usePanel`), every action a spy. */
export const withPanel: Decorator = (Story) => (
  <Ctx
    value={{
      act: fn(),
      answer: fn(),
      hrefOf: () => "#",
      open: fn(),
      project: "/test/workspace",
      prompt: fn(),
      vocab: NO_VOCAB,
    }}
  >
    <Story />
  </Ctx>
);
