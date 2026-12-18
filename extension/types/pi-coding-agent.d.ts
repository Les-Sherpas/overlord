// The slice of omp's extension API (`@oh-my-pi/pi-coding-agent`) the extensions here use. omp ships as one binary with no
// types on disk, so `tsc` checks the extensions against this declaration: widen it when an extension reaches for more.
declare module "@oh-my-pi/pi-coding-agent" {
  /** A parameter schema; `T` is the value the tool receives for it. */
  export interface Schema<T> {
    readonly __value?: T;
  }

  type ObjectOf<P extends Record<string, Schema<unknown>>> = {
    [K in keyof P as undefined extends ValueOf<P[K]> ? never : K]: ValueOf<P[K]>;
  } & {
    [K in keyof P as undefined extends ValueOf<P[K]> ? K : never]?: ValueOf<P[K]>;
  };
  type ValueOf<S> = S extends Schema<infer T> ? T : never;

  export interface Typebox {
    Type: {
      Object: <P extends Record<string, Schema<unknown>>>(properties: P) => Schema<ObjectOf<P>>;
      String: (options?: { description?: string }) => Schema<string>;
      Boolean: (options?: { description?: string }) => Schema<boolean>;
      Optional: <T>(item: Schema<T>) => Schema<T | undefined>;
      Array: <T>(item: Schema<T>, options?: { description?: string }) => Schema<T[]>;
      Literal: <const L extends string>(value: L) => Schema<L>;
      Union: <T>(items: readonly Schema<T>[], options?: { description?: string }) => Schema<T>;
    };
  }

  export interface ZodType<T> extends Schema<T> {
    optional: () => ZodType<T | undefined>;
  }

  export interface Zod {
    object: <P extends Record<string, Schema<unknown>>>(shape: P) => Schema<ObjectOf<P>>;
    string: () => ZodType<string>;
    number: () => ZodType<number>;
    boolean: () => ZodType<boolean>;
    enum: <const V extends readonly [string, ...string[]]>(values: V) => ZodType<V[number]>;
  }

  export interface ExtensionContext {
    readonly cwd: string;
    readonly agent: { readonly kind: "main" | "sub" };
    readonly ui: { notify: (message: string, level: "info" | "warning" | "error") => void };
    isIdle: () => boolean;
  }

  export interface ToolResult {
    content: { type: "text"; text: string }[];
    details?: undefined;
    isError?: boolean;
  }

  export interface ToolDefinition<P> {
    name: string;
    label: string;
    description: string;
    parameters: Schema<P>;
    loadMode: "essential";
    approval?: "read";
    execute: (
      toolCallId: string,
      params: P,
      signal: AbortSignal,
      onUpdate: (partial: ToolResult) => void,
      ctx: ExtensionContext,
    ) => Promise<ToolResult>;
  }

  export interface ToolCallEvent {
    toolName: string;
    toolCallId?: string;
    input: unknown;
  }

  /** A block of a tool result: text, or an image. */
  export type ContentBlock =
    | { type: "text"; text: string }
    | { type: "image"; data: string; mimeType: string };

  export interface ToolResultEvent {
    toolName: string;
    toolCallId: string;
    input: unknown;
    content: ContentBlock[];
    isError?: boolean;
  }

  export interface ExtensionAPI {
    readonly typebox: Typebox;
    readonly zod: Zod;
    registerCommand: (
      name: string,
      command: {
        description: string;
        handler: (args: string, ctx: ExtensionContext) => Promise<void>;
      },
    ) => void;
    registerTool: <P>(tool: ToolDefinition<P>) => void;
    on(
      event: "tool_call",
      handler: (event: ToolCallEvent, ctx: ExtensionContext) => Promise<unknown>,
    ): void;
    on(
      event: "tool_result",
      handler: (
        event: ToolResultEvent,
        ctx: ExtensionContext,
      ) => Promise<{ content?: ContentBlock[] } | undefined>,
    ): void;
    on(event: "session_shutdown", handler: () => Promise<void>): void;
    on(
      event: "session_start" | "session_switch" | "agent_end",
      handler: (event: unknown, ctx: ExtensionContext) => Promise<void>,
    ): void;
    on(
      event: "session_before_switch",
      handler: (event: unknown, ctx: ExtensionContext) => { cancel: true } | undefined,
    ): void;
    getSessionName?: () => string | undefined;
    setSessionName: (name: string) => Promise<void>;
  }
}
