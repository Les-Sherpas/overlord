/**
 * The notification store's world for a story: it outlives a story in the same iframe, so each story starts it empty,
 * then posts what `parameters.notices` says happened, and empties it again when it goes.
 */

import type { Decorator } from "@storybook/react-vite";
import { type ReactNode, useEffect } from "react";
import { notifications } from "@/lib/notify";

function Posted({ run, children }: { readonly run: () => void; readonly children: ReactNode }) {
  useEffect(() => {
    notifications.clear();
    run();
    return () => notifications.clear();
  }, [run]);
  return children;
}

/** Posts `parameters.notices` (a function calling `postNotice`/`postFailure`) into an empty store. */
export const withNotices: Decorator = (Story, { parameters }) => (
  <Posted run={typeof parameters.notices === "function" ? parameters.notices : () => undefined}>
    <Story />
  </Posted>
);
