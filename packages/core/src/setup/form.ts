import type { Preflight, WorkspaceListing } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useConnectMimic, useCreateWorkspace } from "@overlord/api/setup/writes";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type UseQueryResult, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { word } from "../vocab";
import { MIMIC_DEFAULT_URL, modelFor, passes, selectorOf } from "./model";
import { setupText } from "./setup.i18n";
import { nameProblem, type Outcome, randomName } from "./steps";

/** Whole seconds since `running` turned true, 0 while it is false. */
function useElapsed(running: boolean): number {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    if (!running) {
      setSeconds(0);
      return;
    }
    const start = Date.now();
    const timer = setInterval(() => setSeconds(Math.floor((Date.now() - start) / 1000)), 1000);
    return () => clearInterval(timer);
  }, [running]);
  return seconds;
}

/** What is left before "Create and start" can run, in a sentence; null when nothing is. */
function blockerOf(
  data: Preflight | undefined,
  failed: boolean,
  model: string | null,
  nameError: string | null,
): string | null {
  if (data === undefined) {
    return setupText(failed ? "checksFailed" : "checking");
  }
  if (failed) {
    return setupText("lastCheckFailed");
  }
  if (!passes(data, "session-host")) {
    return setupText("hostDown", { sessions: word(NO_VOCAB, "session", { many: true }) });
  }
  if (model === null) {
    return setupText("chooseModel");
  }
  return nameError === null ? null : setupText("fixName");
}

/**
 * The setup form's state: the model (the preferred one unless another is picked), the workspace's name (picked for the
 * user) and the create. "Create and start" waits for a session host that answers, a model, and a name nobody has. A
 * refusal after the main session started leaves a workspace recorded: it is handed on as the outcome only when the
 * workspaces read after it hold the key, and the form then says nothing more; a refusal before anything started stays
 * here. Once created, `onCreated` opens the main session's chat.
 */
export function useSetupForm({
  project,
  workspaces,
  check,
  onOutcome,
  onCreated,
}: {
  readonly project: string;
  readonly workspaces: WorkspaceListing[];
  readonly check: UseQueryResult<Preflight>;
  readonly onOutcome: (outcome: Outcome) => void;
  readonly onCreated: () => Promise<void>;
}) {
  const [picked, setPicked] = useState<string | null>(null);
  const [name, setName] = useState(() => randomName(workspaces));
  // The workspaces read after a refusal failed too: whether anything was created is not known.
  const [unsure, setUnsure] = useState(false);
  const data = check.data;
  const modelsOk = data !== undefined && passes(data, "models");
  const models = useQuery({ ...modelsQuery, enabled: modelsOk, retry: false });
  const model = modelFor(data, models.data?.models, picked);
  const nameError = nameProblem(name, project, workspaces);
  const create = useCreateWorkspace(project, {
    onCreated,
    onMutate: () => setUnsure(false),
    onRefused: (e, recorded) => {
      if (recorded === null) {
        setUnsure(true);
      } else if (recorded) {
        onOutcome({ error: messageOf(e) });
      }
    },
  });
  const elapsed = useElapsed(create.isPending);
  const blocker = blockerOf(data, check.isError, model, nameError);
  const blocked = blocker !== null || model === null;
  return {
    blocked,
    blocker,
    createError: create.isError ? messageOf(create.error) : null,
    creating: create.isPending,
    elapsed,
    model,
    models,
    name,
    nameError,
    setName,
    setPicked,
    shuffle: () => setName((n) => randomName(workspaces, Math.random, n)),
    submit: () => {
      if (!blocked && !create.isPending) {
        create.mutate({ model: selectorOf(model), name: name.trim() });
      }
    },
    unsure,
  };
}

/**
 * What Mimic's standing says above its form, when there is something to say: its words, and for a fault what to do
 * next (`fix`), as Settings' Mimic card says it.
 */
export function mimicSays(p: Preflight): {
  readonly text: string;
  readonly tone: "ok" | "destructive";
  readonly fix: string | null;
} | null {
  switch (p.mimic) {
    case "connected":
      return { fix: null, text: setupText("connected"), tone: "ok" };
    case "refused":
      return {
        fix: setupText("mimicRefusedFix"),
        text: setupText("mimicRefused"),
        tone: "destructive",
      };
    case "unreachable":
      return {
        fix: setupText("mimicUnreachableFix"),
        text: setupText("mimicUnreachable", { url: p.mimicUrl ?? MIMIC_DEFAULT_URL }),
        tone: "destructive",
      };
    case "unconfigured":
      return null;
    // Mimic took its key: the setup shows the Claude sign-in, not the address and key form.
    case "no-account":
      return null;
    default:
      return p.mimic satisfies never;
  }
}

/** Why Connect cannot run yet, in a sentence: a field left empty; null when both are filled. */
function missingOf(url: string, key: string): string | null {
  const noUrl = url.trim() === "";
  const noKey = key.trim() === "";
  if (noUrl && noKey) {
    return setupText("typeAddressAndKey");
  }
  if (noUrl) {
    return setupText("typeAddress");
  }
  return noKey ? setupText("typeKey") : null;
}

/** A server refusal as the sentence the page shows: capitalised, with its full stop. */
function sentence(error: unknown): string {
  const said = messageOf(error);
  return `${said.charAt(0).toUpperCase()}${said.slice(1)}.`;
}

/** Mimic's address and key: overlordd checks the key with Mimic, keeps both, and writes the models omp reads. */
export function useMimicForm(data: Preflight) {
  const [url, setUrl] = useState(data.mimicUrl ?? MIMIC_DEFAULT_URL);
  const [key, setKey] = useState("");
  const save = useConnectMimic(() => setKey(""));
  const missing = missingOf(url, key);
  const empty = missing !== null;
  return {
    empty,
    key,
    /** Why Connect waits, said beside it; null once both fields are filled. */
    missing,
    pending: save.isPending,
    refusal: save.isError ? sentence(save.error) : null,
    says: mimicSays(data),
    setKey,
    setUrl,
    submit: () => {
      if (!empty && !save.isPending) {
        save.mutate({ key, url });
      }
    },
    url,
  };
}
