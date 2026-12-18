import { useState } from "react";
import type { Builtin } from "./slash";
import { type Compact, useCompact } from "./useCompact";
import { type NewConversation, useNewConversation } from "./useNewConversation";

export type Builtins = {
  readonly model: {
    readonly open: boolean;
    readonly setOpen: (open: boolean) => void;
    readonly query: string;
    readonly setQuery: (query: string) => void;
  };
  readonly tree: { readonly open: boolean; readonly setOpen: (open: boolean) => void };
  /** The warning before the session's conversation is resumed in a terminal: `confirm` opens it. */
  readonly resume: {
    readonly open: boolean;
    readonly setOpen: (open: boolean) => void;
    readonly confirm: () => void;
  };
  readonly compact: Compact;
  readonly newConversation: NewConversation;
  /** Runs a command the page handles itself: each opens its dialog, `args` filling it. */
  readonly run: (command: Builtin, args: string) => void;
};

/** What the page's own commands act through: the writes, where a failure is shown, and the session's state. */
type BuiltinActions = {
  readonly compact: (instructions: string) => Promise<unknown>;
  readonly startNew: () => Promise<unknown>;
  readonly report: (error: string | null) => void;
  readonly onCompacted: () => void;
  readonly onStarted: () => void;
  /** A turn is running. */
  readonly busy: boolean;
  /** The slug of the ticket the session holds; null when it holds none. */
  readonly ticket: string | null;
  /** Opens a terminal running omp's own login (`omp login [provider]`); `provider` empty: omp's provider picker. */
  readonly login: (provider: string) => void;
  /** Opens a terminal running omp, where the user types `/logout`: omp has no logout command line. */
  readonly logout: () => void;
  /** Opens a terminal resuming the session's own conversation in omp (`omp -r <its session file>`). */
  readonly resume: () => void;
};

/** The dialogs of the page's own commands (`/new`, `/model`, `/tree`, `/compact`), what opens them, and the terminals
 * `/login` and `/logout` open. */
export function useBuiltins({
  busy,
  compact,
  login,
  logout,
  resume,
  onCompacted,
  onStarted,
  report,
  startNew,
  ticket,
}: BuiltinActions): Builtins {
  const [modelOpen, setModelOpen] = useState(false);
  const [modelQuery, setModelQuery] = useState("");
  const [treeOpen, setTreeOpen] = useState(false);
  const [resumeOpen, setResumeOpen] = useState(false);
  const compacting = useCompact(compact, report, onCompacted);
  const newConversation = useNewConversation({ busy, onStarted, report, startNew, ticket });
  const run = (command: Builtin, args: string) => {
    switch (command) {
      case "new":
        newConversation.request();
        return;
      case "model":
        setModelQuery(args);
        setModelOpen(true);
        return;
      case "tree":
        setTreeOpen(true);
        return;
      case "compact":
        compacting.setAsk(args);
        return;
      case "login":
        login(args);
        return;
      case "logout":
        logout();
        return;
    }
  };
  return {
    compact: compacting,
    model: { open: modelOpen, query: modelQuery, setOpen: setModelOpen, setQuery: setModelQuery },
    newConversation,
    run,
    resume: {
      confirm: () => {
        setResumeOpen(false);
        resume();
      },
      open: resumeOpen,
      setOpen: setResumeOpen,
    },
    tree: { open: treeOpen, setOpen: setTreeOpen },
  };
}
