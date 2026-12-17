// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { configureApi } from "../client";
import { snapshotQuery } from "../snapshot";
import { serve } from "../testing/fakeOverlordd";
import raw from "../testing/fixtures/snapshot.json";
import { testPlatform } from "../testing/platform";
import { snapshotOf } from "../testing/snapshot";
import { settingsQuery } from "./query";
import { useWriteSetting } from "./writes";

const P = "/p";
const snapshotFixture = snapshotOf(raw);
let queryClient: QueryClient;

beforeEach(() => {
  queryClient = new QueryClient();
  configureApi(testPlatform({}), queryClient);
});

afterEach(() => queryClient.clear());

function write(id: string) {
  const wrapper = ({ children }: { children: ReactNode }) =>
    createElement(QueryClientProvider, { client: queryClient }, children);
  const callbacks = {
    onMutate: () => undefined,
    onRefreshed: () => undefined,
    onWritten: () => undefined,
  };
  return renderHook(() => useWriteSetting(P, id, callbacks), { wrapper });
}

describe("writing a setting", () => {
  it("reads the settings again, and the snapshot too when it is the panel's language, which the snapshot carries", async () => {
    serve({
      "PUT /api/settings/:id": () => ({
        applies: "live",
        changed: true,
        control: { k: "text" },
        id: "x",
        label: "x",
        note: "",
        section: "Panel",
        source: "settings table",
        value: "fr",
        visible: true,
      }),
    });
    for (const id of ["panel.language", "panel.interval"]) {
      queryClient.setQueryData(settingsQuery(P).queryKey, { rows: [], sections: [] });
      queryClient.setQueryData(snapshotQuery(P).queryKey, snapshotFixture);
      const { result } = write(id);
      result.current.mutate({ unset: false, value: "fr" });
      await waitFor(() => expect(result.current.isSuccess).toBe(true));
      expect(queryClient.getQueryState(settingsQuery(P).queryKey)?.isInvalidated, id).toBe(true);
      expect(queryClient.getQueryState(snapshotQuery(P).queryKey)?.isInvalidated, id).toBe(
        id === "panel.language",
      );
    }
  });
});
