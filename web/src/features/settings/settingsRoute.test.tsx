import { settingsQuery } from "@overlord/api/settings/query";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient } from "@tanstack/react-query";
import { waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { Route } from "@/routes/_authed/settings";

it("warms the project's settings from the route's loader, under the key the page reads", async () => {
  const settings = { rows: [], sections: [], tabs: [] };
  const calls = serve({ "GET /api/settings": () => settings });
  const queryClient = new QueryClient();
  const options = Route.options as unknown as {
    readonly loaderDeps: (match: { search: { project: string } }) => { project: string };
    readonly loader: (match: {
      context: { queryClient: QueryClient };
      deps: { project: string };
    }) => void;
  };
  const deps = options.loaderDeps({ search: { project: "/p" } });
  options.loader({ context: { queryClient }, deps });
  await waitFor(() =>
    expect(queryClient.getQueryData(settingsQuery("/p").queryKey)).toEqual(settings),
  );
  expect(calls.map((c) => c.path)).toEqual(["/api/settings"]);
});
