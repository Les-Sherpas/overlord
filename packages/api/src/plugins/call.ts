/**
 * A plugin frame's `call`, run against `/api/plugin/v1` (README section 4): the params are checked with the generated
 * zod path and query schemas, the generated sdk function of the operation runs under the plugin's id header, and the
 * outcome is a value or a typed error. The sdk checks the response against its schema.
 */
import { z } from "zod";
import {
  deleteApiPluginV1StorageValue,
  getApiPluginV1Artifacts,
  getApiPluginV1Asks,
  getApiPluginV1EcluseQueues,
  getApiPluginV1Files,
  getApiPluginV1Pins,
  getApiPluginV1Sessions,
  getApiPluginV1SessionsBySessionTranscript,
  getApiPluginV1Settings,
  getApiPluginV1StorageKeys,
  getApiPluginV1StorageValue,
  getApiPluginV1Tickets,
  getApiPluginV1TicketsBySlug,
  getApiPluginV1Todos,
  getApiPluginV1Workspace,
  postApiPluginV1GithubGraphql,
  postApiPluginV1NetFetch,
  postApiPluginV1PinsByIdDone,
  postApiPluginV1PinsByIdUndone,
  putApiPluginV1StorageValue,
} from "../client/sdk.gen";
import type { PluginBridgeError, PluginGithubFailure, PluginOperation } from "../client/types.gen";
import {
  zDeleteApiPluginV1StorageValueQuery,
  zGetApiPluginV1ArtifactsQuery,
  zGetApiPluginV1AsksQuery,
  zGetApiPluginV1EcluseQueuesQuery,
  zGetApiPluginV1FilesQuery,
  zGetApiPluginV1PinsQuery,
  zGetApiPluginV1SessionsBySessionTranscriptPath,
  zGetApiPluginV1SessionsBySessionTranscriptQuery,
  zGetApiPluginV1SessionsQuery,
  zGetApiPluginV1SettingsQuery,
  zGetApiPluginV1StorageKeysQuery,
  zGetApiPluginV1StorageValueQuery,
  zGetApiPluginV1TicketsBySlugPath,
  zGetApiPluginV1TicketsBySlugQuery,
  zGetApiPluginV1TicketsQuery,
  zGetApiPluginV1TodosQuery,
  zPluginBridgeErrorCode,
  zPluginBridgeErrorReason,
  zPluginGithubFailure,
  zPostApiPluginV1GithubGraphqlBody,
  zPostApiPluginV1GithubGraphqlQuery,
  zPostApiPluginV1NetFetchBody,
  zPostApiPluginV1NetFetchQuery,
  zPostApiPluginV1PinsByIdDonePath,
  zPostApiPluginV1PinsByIdDoneQuery,
  zPostApiPluginV1PinsByIdUndonePath,
  zPostApiPluginV1PinsByIdUndoneQuery,
  zPutApiPluginV1StorageValueBody,
  zPutApiPluginV1StorageValueQuery,
} from "../client/zod.gen";

export type PluginCallOutcome =
  | { readonly ok: true; readonly value: unknown }
  | { readonly ok: false; readonly error: PluginBridgeError };

type Request = {
  readonly headers: { readonly "x-overlord-plugin": string };
  readonly body?: object;
  readonly path?: object;
  readonly query: object;
  readonly throwOnError: true;
};
type Run = (request: Request) => Promise<{ readonly data: unknown }>;
type Shape = z.ZodObject<z.ZodRawShape>;

/**
 * One operation: its generated sdk function and the schemas of its path parameters, of its query without `project` and
 * of its JSON body. A frame's `params` is one flat object: each key goes where its schema names it.
 */
type Operation = {
  readonly run: Run;
  readonly path: Shape | null;
  readonly query: Shape;
  readonly body?: Shape;
};

const noParams = z.object({});
const withoutProject = (query: Shape): Shape => query.omit({ project: true });
// The sdk functions are typed per operation; the table calls them all through the one shape they share.
const sdk = (fn: unknown): Run => fn as Run;

const OPERATIONS: Record<PluginOperation, Operation> = {
  "artifacts.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1ArtifactsQuery),
    run: sdk(getApiPluginV1Artifacts),
  },
  "asks.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1AsksQuery),
    run: sdk(getApiPluginV1Asks),
  },
  "ecluse.queues": {
    path: null,
    query: withoutProject(zGetApiPluginV1EcluseQueuesQuery),
    run: sdk(getApiPluginV1EcluseQueues),
  },
  "files.read": {
    path: null,
    query: withoutProject(zGetApiPluginV1FilesQuery),
    run: sdk(getApiPluginV1Files),
  },
  "github.graphql": {
    body: zPostApiPluginV1GithubGraphqlBody as unknown as Shape,
    path: null,
    query: withoutProject(zPostApiPluginV1GithubGraphqlQuery),
    run: sdk(postApiPluginV1GithubGraphql),
  },
  "net.fetch": {
    body: zPostApiPluginV1NetFetchBody as unknown as Shape,
    path: null,
    query: withoutProject(zPostApiPluginV1NetFetchQuery),
    run: sdk(postApiPluginV1NetFetch),
  },
  "pins.done": {
    path: zPostApiPluginV1PinsByIdDonePath,
    query: withoutProject(zPostApiPluginV1PinsByIdDoneQuery),
    run: sdk(postApiPluginV1PinsByIdDone),
  },
  "pins.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1PinsQuery),
    run: sdk(getApiPluginV1Pins),
  },
  "pins.undone": {
    path: zPostApiPluginV1PinsByIdUndonePath,
    query: withoutProject(zPostApiPluginV1PinsByIdUndoneQuery),
    run: sdk(postApiPluginV1PinsByIdUndone),
  },
  "sessions.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1SessionsQuery),
    run: sdk(getApiPluginV1Sessions),
  },
  "sessions.transcript": {
    path: zGetApiPluginV1SessionsBySessionTranscriptPath,
    query: withoutProject(zGetApiPluginV1SessionsBySessionTranscriptQuery),
    run: sdk(getApiPluginV1SessionsBySessionTranscript),
  },
  "settings.get": {
    path: null,
    query: withoutProject(zGetApiPluginV1SettingsQuery),
    run: sdk(getApiPluginV1Settings),
  },
  "storage.delete": {
    path: null,
    query: withoutProject(zDeleteApiPluginV1StorageValueQuery),
    run: sdk(deleteApiPluginV1StorageValue),
  },
  "storage.get": {
    path: null,
    query: withoutProject(zGetApiPluginV1StorageValueQuery),
    run: sdk(getApiPluginV1StorageValue),
  },
  "storage.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1StorageKeysQuery),
    run: sdk(getApiPluginV1StorageKeys),
  },
  "storage.set": {
    body: zPutApiPluginV1StorageValueBody as unknown as Shape,
    path: null,
    query: withoutProject(zPutApiPluginV1StorageValueQuery),
    run: sdk(putApiPluginV1StorageValue),
  },
  "tickets.get": {
    path: zGetApiPluginV1TicketsBySlugPath,
    query: withoutProject(zGetApiPluginV1TicketsBySlugQuery),
    run: sdk(getApiPluginV1TicketsBySlug),
  },
  "tickets.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1TicketsQuery),
    run: sdk(getApiPluginV1Tickets),
  },
  "todos.list": {
    path: null,
    query: withoutProject(zGetApiPluginV1TodosQuery),
    run: sdk(getApiPluginV1Todos),
  },
  "workspace.get": {
    path: null,
    query: noParams,
    run: sdk(getApiPluginV1Workspace),
  },
};

/** `params` split into the path parameters, the query and the body of `operation`, or the first thing wrong with them. */
function checkParams(
  operation: Operation,
  params: unknown,
): { ok: true; path?: object; query: object; body?: object } | { ok: false; message: string } {
  const pathShape = operation.path?.shape ?? {};
  const bodyShape = operation.body?.shape ?? {};
  const checked = z
    .object({ ...pathShape, ...bodyShape, ...operation.query.shape })
    .safeParse(params ?? {});
  if (!checked.success) {
    return { message: checked.error.issues[0]?.message ?? "the parameters do not fit", ok: false };
  }
  const entries = Object.entries(checked.data);
  const within = (shape: object) => entries.filter(([key]) => key in shape);
  const query = entries.filter(([key]) => !(key in pathShape) && !(key in bodyShape));
  return {
    ok: true,
    ...(operation.path === null ? {} : { path: Object.fromEntries(within(pathShape)) }),
    ...(operation.body === undefined ? {} : { body: Object.fromEntries(within(bodyShape)) }),
    query: Object.fromEntries(query),
  };
}

function failure(thrown: unknown): PluginBridgeError {
  const body =
    typeof thrown === "object" && thrown !== null ? (thrown as Record<string, unknown>) : {};
  const message = typeof body["error"] === "string" ? body["error"] : "The request failed.";
  const code = zPluginBridgeErrorCode.safeParse(body["code"]);
  if (code.success) {
    const reason = zPluginBridgeErrorReason.safeParse(body["reason"]);
    const github = zPluginGithubFailure.safeParse(body["github"]);
    return {
      code: code.data,
      message,
      ...(reason.success ? { reason: reason.data } : {}),
      // zod types an optional field as `T | undefined`; parsed from JSON, it is absent instead, as the type says.
      ...(github.success ? { github: github.data as PluginGithubFailure } : {}),
    };
  }
  if (thrown instanceof TypeError) {
    return { code: "unavailable", message: "Overlord could not be reached." };
  }
  return { code: "upstream", message };
}

/** Runs `op` of `/api/plugin/v1` for `plugin` in workspace `project`; never throws. */
export async function callPluginOperation(call: {
  readonly plugin: string;
  readonly project: string;
  readonly op: PluginOperation;
  readonly params: unknown;
}): Promise<PluginCallOutcome> {
  const operation = OPERATIONS[call.op];
  const checked = checkParams(operation, call.params);
  if (!checked.ok) {
    return {
      error: { code: "invalid_params", message: `${call.op}: ${checked.message}` },
      ok: false,
    };
  }
  try {
    const { data } = await operation.run({
      headers: { "x-overlord-plugin": call.plugin },
      ...(checked.body === undefined ? {} : { body: checked.body }),
      ...(checked.path === undefined ? {} : { path: checked.path }),
      query: { ...checked.query, project: call.project },
      throwOnError: true,
    });
    return { ok: true, value: data };
  } catch (thrown) {
    return { error: failure(thrown), ok: false };
  }
}
