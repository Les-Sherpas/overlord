import type {
  PluginBridgeErrorCode,
  PluginBridgeErrorReason,
  PluginGithubFailure,
} from "./contract.gen.ts";

const CODES: Record<PluginBridgeErrorCode, true> = {
  invalid_params: true,
  not_found: true,
  permission_denied: true,
  rate_limited: true,
  unavailable: true,
  unsupported: true,
  upstream: true,
};

export function isBridgeErrorCode(value: string): value is PluginBridgeErrorCode {
  return Object.hasOwn(CODES, value);
}

/**
 * A request the host refused or could not do: its code, its reason when the host knows more (contract 1.3), and why
 * GitHub refused when a GitHub read failed (contract 1.10).
 */
export class PluginRequestError extends Error {
  readonly code: PluginBridgeErrorCode;
  readonly reason: PluginBridgeErrorReason | null;
  readonly github: PluginGithubFailure | null;

  constructor(
    code: PluginBridgeErrorCode,
    message: string,
    reason: PluginBridgeErrorReason | null = null,
    github: PluginGithubFailure | null = null,
  ) {
    super(message);
    this.name = "PluginRequestError";
    this.code = code;
    this.reason = reason;
    this.github = github;
  }
}

/** Thrown by connect() when the page runs outside Overlord, which is what injects the kit. */
export class PluginKitMissingError extends Error {
  constructor() {
    super(
      "window.overlordPlugin is missing: this screen must run inside Overlord, which injects the plugin kit.",
    );
    this.name = "PluginKitMissingError";
  }
}

/** Awaits a kit request and rethrows its refusal as this package's PluginRequestError. */
export async function refusals<T>(request: Promise<T>): Promise<T> {
  try {
    return await request;
  } catch (error) {
    throw toRequestError(error);
  }
}

function toRequestError(error: unknown): unknown {
  if (
    error instanceof Error &&
    error.name === "PluginRequestError" &&
    "code" in error &&
    typeof error.code === "string" &&
    isBridgeErrorCode(error.code)
  ) {
    const reason = "reason" in error ? (error.reason as PluginBridgeErrorReason | null) : null;
    const github = "github" in error ? (error.github as PluginGithubFailure | null) : null;
    return new PluginRequestError(error.code, error.message, reason ?? null, github ?? null);
  }
  return error;
}
