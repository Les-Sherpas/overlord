import type { Models, Preflight, WorkspaceListing } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useConnectMimic, useCreateWorkspace } from "@overlord/api/setup/writes";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type UseQueryResult, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { isModelPairAvailable } from "../models";
import { word } from "../vocab";
import { MIMIC_DEFAULT_URL, modelFor, passes } from "./model";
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
  modelBlocker: string | null,
  nameError: string | null,
): string | null {
  if (data === undefined) {
    return failed ? "The checks could not run." : "Checking this Mac…";
  }
  if (failed) {
    return "The last check could not run; it runs again by itself.";
  }
  if (!passes(data, "session-host")) {
    return `The service that runs ${word(NO_VOCAB, "session", { many: true })} is not answering.`;
  }
  return modelBlocker ?? (nameError === null ? null : "Fix the name to continue.");
}

/** The setup preflight established that Mimic isn't usable; don't offer stale OMP entries for it. */
function withoutMimic(listed: Models): Models {
  return {
    ...listed,
    models: listed.models.filter((model) => !model.startsWith("mimic/")),
  };
}

/**
 * The setup form's state: the model (the first in OMP's available list unless picked), the workspace's name (picked for the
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
  const queryClient = useQueryClient();
  const [picked, setPicked] = useState<{ model: string; effort: string | null } | null>(null);
  const [modelPending, setModelPending] = useState(false);
  const [name, setName] = useState(() => randomName(workspaces));
  // The workspaces read after a refusal failed too: whether anything was created is not known.
  const [unsure, setUnsure] = useState(false);
  const data = check.data;
  const modelsOk = data !== undefined && passes(data, "models");
  const models = useQuery({
    ...modelsQuery,
    enabled: modelsOk,
    retry: false,
    ...(data?.mimic === "connected" ? {} : { select: withoutMimic }),
  });
  const model = modelFor(data, models.data?.models, picked?.model ?? null);
  const effort = picked?.effort ?? null;
  const modelError =
    model !== null &&
    !isModelPairAvailable(model, effort, models.data?.models, models.data?.efforts)
      ? "This model or effort is no longer available."
      : null;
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
  const modelBlocker =
    model === null
      ? "Choose an AI model to continue."
      : modelPending
        ? "Finish choosing the model and effort."
        : modelError !== null
          ? "Choose an available AI model to continue."
          : null;
  const blocker = blockerOf(data, check.isError, modelBlocker, nameError);
  const blocked = blocker !== null || model === null;
  return {
    blocked,
    blocker,
    createError: create.isError ? messageOf(create.error) : null,
    creating: create.isPending,
    effort,
    elapsed,
    model,
    modelError,
    models,
    name,
    nameError,
    setModelPending,
    setName,
    setPicked: (model: string | null, effort: string | null) => {
      if (model !== null) {
        setPicked({ effort, model });
      }
    },
    shuffle: () => setName((n) => randomName(workspaces, Math.random, n)),
    submit: () => {
      if (blocked || create.isPending) {
        return;
      }
      const latest = queryClient.getQueryData(modelsQuery.queryKey);
      if (isModelPairAvailable(model, effort, latest?.models, latest?.efforts)) {
        create.mutate({ model, modelEffort: effort, name: name.trim() });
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
      return { fix: null, text: "Connected", tone: "ok" };
    case "refused":
      return {
        fix: "Type its key again below, then Connect.",
        text: "Mimic refused its key",
        tone: "destructive",
      };
    case "unreachable":
      return {
        fix: "Start Mimic, or fix its address below, then Connect.",
        text: `Mimic unreachable at ${p.mimicUrl ?? MIMIC_DEFAULT_URL}`,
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
    return "Type Mimic's address and key to connect.";
  }
  if (noUrl) {
    return "Type Mimic's address to connect.";
  }
  return noKey ? "Type Mimic's key to connect." : null;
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
