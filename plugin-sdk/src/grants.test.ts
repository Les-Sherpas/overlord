import { describe, expect, test as it } from "bun:test";
import { readFileSync } from "node:fs";
import type { Permission, PluginOperation } from "./contract.gen.ts";
import {
  actionDenied,
  callDenied,
  fileDenied,
  linkAllowed,
  OPERATION_PERMISSION,
  permissionDenied,
  subscribeDenied,
  transcriptDenied,
  ungrantedTopics,
} from "./grants.ts";

describe("OPERATION_PERMISSION", () => {
  it("matches the x-overlord-permission of every /api/plugin/v1 path in openapi.json", () => {
    const spec = JSON.parse(
      readFileSync(new URL("../../openapi.json", import.meta.url), "utf8"),
    ) as { paths: Record<string, Record<string, Record<string, unknown>>> };
    const operations: Record<string, PluginOperation> = {
      "get /api/plugin/v1/artifacts": "artifacts.list",
      "get /api/plugin/v1/asks": "asks.list",
      "get /api/plugin/v1/ecluse/queues": "ecluse.queues",
      "get /api/plugin/v1/files": "files.read",
      "get /api/plugin/v1/pins": "pins.list",
      "get /api/plugin/v1/sessions": "sessions.list",
      "get /api/plugin/v1/sessions/{session}/transcript": "sessions.transcript",
      "get /api/plugin/v1/tickets": "tickets.list",
      "get /api/plugin/v1/tickets/{slug}": "tickets.get",
      "delete /api/plugin/v1/storage/value": "storage.delete",
      "get /api/plugin/v1/settings": "settings.get",
      "get /api/plugin/v1/storage/keys": "storage.list",
      "get /api/plugin/v1/storage/value": "storage.get",
      "put /api/plugin/v1/storage/value": "storage.set",
      "get /api/plugin/v1/todos": "todos.list",
      "get /api/plugin/v1/workspace": "workspace.get",
      "post /api/plugin/v1/github/graphql": "github.graphql",
      "post /api/plugin/v1/pins/{id}/done": "pins.done",
      "post /api/plugin/v1/pins/{id}/undone": "pins.undone",
    };
    const declared: Record<string, unknown> = {};
    for (const [path, methods] of Object.entries(spec.paths)) {
      for (const [method, operation] of Object.entries(methods)) {
        if (path.startsWith("/api/plugin/v1/")) {
          declared[`${method} ${path}`] = operation["x-overlord-permission"];
        }
      }
    }
    expect(Object.keys(declared).sort()).toEqual(Object.keys(operations).sort());
    for (const [key, name] of Object.entries(operations)) {
      const implicit = ["workspace.read", "storage", "settings"];
      const permission = implicit.includes(declared[key] as string) ? null : declared[key];
      expect(OPERATION_PERMISSION[name]).toBe(permission as never);
    }
    expect(Object.keys(OPERATION_PERMISSION).sort()).toEqual(Object.values(operations).sort());
  });
});

describe("permissionDenied", () => {
  const sessions: Permission[] = [{ kind: "sessions.read" }];

  it("lets the implicit workspace read through with no grant", () => {
    expect(permissionDenied([], "workspace.get")).toBeNull();
  });

  it("lets a granted operation through and refuses an ungranted one with a typed error", () => {
    expect(permissionDenied(sessions, "sessions.list")).toBeNull();
    expect(permissionDenied(sessions, "tickets.list")).toMatchObject({
      code: "permission_denied",
      message: expect.stringContaining("tickets.read"),
    });
  });
});

describe("callDenied", () => {
  const transcript: Permission[] = [{ kind: "transcript.read", sessions: "main" }];
  const files: Permission[] = [{ kind: "files.read", paths: ["~/notes.md"] }];

  it("holds sessions.transcript to the session its transcript.read covers", () => {
    expect(callDenied(transcript, "sessions.transcript", { session: "Lead" }, "Lead")).toBeNull();
    expect(callDenied(transcript, "sessions.transcript", { session: "Ann" }, "Lead")).toMatchObject(
      { code: "permission_denied", message: expect.stringContaining("Ann's") },
    );
  });

  it("holds files.read to the declared paths, and refuses first on a missing permission", () => {
    expect(callDenied(files, "files.read", { path: "~/notes.md" }, null)).toBeNull();
    expect(callDenied(files, "files.read", { path: "~/other.md" }, null)).toMatchObject({
      message: "~/other.md is not a file this plugin declared in files.read.",
    });
    expect(callDenied([], "files.read", { path: "~/notes.md" }, null)).toMatchObject({
      message: "files.read needs the files.read permission, which was not allowed.",
    });
  });
});

describe("actionDenied", () => {
  it("lets badge and subtitle through with no grant", () => {
    expect(actionDenied([], { a: "setBadge" })).toBeNull();
    expect(actionDenied([], { a: "setSubtitle" })).toBeNull();
  });

  it("needs artifacts.read for openArtifact and a links origin for openUrl", () => {
    expect(actionDenied([{ kind: "artifacts.read" }], { a: "openArtifact" })).toBeNull();
    expect(actionDenied([], { a: "openArtifact" })).toMatchObject({
      code: "permission_denied",
      message: expect.stringContaining("artifacts.read"),
    });
    expect(actionDenied([{ kind: "chat.cite" }], { a: "cite" })).toBeNull();
    expect(actionDenied([], { a: "cite" })).toMatchObject({
      code: "permission_denied",
      message: expect.stringContaining("chat.cite"),
    });
    const links: Permission[] = [{ kind: "links", origins: ["https://github.com"] }];
    expect(actionDenied(links, { a: "openUrl", url: "https://github.com/x" })).toBeNull();
    expect(actionDenied(links, { a: "openUrl", url: "https://evil.example/" })).toMatchObject({
      code: "permission_denied",
    });
  });
});

describe("linkAllowed", () => {
  const grants: Permission[] = [{ kind: "links", origins: ["https://github.com"] }];

  it("accepts an https page of a granted origin, whatever the case of its host", () => {
    expect(linkAllowed(grants, "https://github.com/Les-Sherpas/overlord?q=1#x")).toBe(true);
    expect(linkAllowed(grants, "https://GitHub.com/x")).toBe(true);
  });

  it("refuses http, userinfo, another origin or port, a bad URL and a plugin with no links grant", () => {
    expect(linkAllowed(grants, "http://github.com/x")).toBe(false);
    expect(linkAllowed(grants, "https://user@github.com/x")).toBe(false);
    expect(linkAllowed(grants, "https://user:pw@github.com/x")).toBe(false);
    expect(linkAllowed(grants, "https://evil.example/x")).toBe(false);
    expect(linkAllowed(grants, "https://github.com.evil.example/x")).toBe(false);
    expect(linkAllowed(grants, "https://github.com:8443/x")).toBe(false);
    expect(linkAllowed(grants, "javascript:alert(1)")).toBe(false);
    expect(linkAllowed(grants, "not a url")).toBe(false);
    expect(
      linkAllowed([{ kind: "network", origins: ["https://github.com"] }], "https://github.com/"),
    ).toBe(false);
  });

  it("accepts the host's own loopback over http only when that origin is granted", () => {
    const local: Permission[] = [{ kind: "links", origins: ["http://localhost:4387"] }];
    expect(linkAllowed(local, "http://localhost:4387/session/a")).toBe(true);
    expect(linkAllowed(local, "http://localhost:4388/session/a")).toBe(false);
    expect(linkAllowed(local, "http://127.0.0.1:4387/session/a")).toBe(false);
    expect(
      linkAllowed([{ kind: "links", origins: ["http://localhost"] }], "http://localhost/"),
    ).toBe(false);
    expect(linkAllowed(grants, "http://localhost:4387/")).toBe(false);
  });
});

describe("fileDenied", () => {
  const grants: Permission[] = [
    { kind: "files.read", paths: ["~/.lavish-axi/state.json", "/srv/notes/*.md"] },
  ];

  it("lets through a path a declaration covers, a glob part matching one part", () => {
    expect(fileDenied(grants, "~/.lavish-axi/state.json")).toBeNull();
    expect(fileDenied(grants, "/srv/notes/a.md")).toBeNull();
  });

  it("leaves an absolute request against a ~/ declaration to the server, which knows the home folder", () => {
    expect(fileDenied(grants, "/home/ann/.lavish-axi/state.json")).toBeNull();
  });

  it("refuses a path no declaration covers, a dot-dot, a relative path, and a plugin with no files.read", () => {
    for (const path of [
      "~/.lavish-axi/other.json",
      "/home/ann/.lavish-axi/other.json",
      "/.lavish-axi/state.json",
      "/srv/notes/a.mdx",
      "/srv/notes/sub/a.md",
      "/srv/notes/../notes/a.md",
      "~/.lavish-axi/../.ssh/id_ed25519",
      "srv/notes/a.md",
    ]) {
      expect(fileDenied(grants, path)).toMatchObject({ code: "permission_denied" });
    }
    expect(fileDenied([], "~/.lavish-axi/state.json")).toMatchObject({
      code: "permission_denied",
    });
  });
});

describe("transcriptDenied", () => {
  const main: Permission[] = [{ kind: "transcript.read", sessions: "main" }];
  const any: Permission[] = [{ kind: "transcript.read", sessions: "any" }];

  it("lets the main session through a main-only grant and any session through an any grant", () => {
    expect(transcriptDenied(main, "Lead", "Lead")).toBeNull();
    expect(transcriptDenied(any, "Ann", "Lead")).toBeNull();
    expect(transcriptDenied(any, "Ann", null)).toBeNull();
  });

  it("refuses another session on a main-only grant, a session when no main exists, and any other permission", () => {
    for (const [grants, session, main_] of [
      [main, "Ann", "Lead"],
      [main, "Lead", null],
      [[{ kind: "sessions.read" }], "Lead", "Lead"],
    ] as const) {
      expect(transcriptDenied(grants, session, main_)).toMatchObject({
        code: "permission_denied",
        message: expect.stringContaining(`${session}'s conversation`),
      });
    }
  });
});

describe("subscribeDenied", () => {
  const sessions: Permission[] = [{ kind: "sessions.read" }];

  it("opens a topic any one of its permissions opens, and the plugin's own with none", () => {
    expect(subscribeDenied([{ kind: "asks.read" }], ["snapshot", "plugin"])).toBeNull();
    expect(subscribeDenied(sessions, ["sessions", "session-status", "plugin"])).toBeNull();
  });

  it("refuses the whole subscription naming each topic that no grant opens", () => {
    expect(subscribeDenied(sessions, ["sessions", "artifacts", "todos"])).toMatchObject({
      code: "permission_denied",
      message: expect.stringMatching(/artifacts, todos.*artifacts\.read.*todos\.read/u),
    });
    expect(ungrantedTopics([], ["plugin-files"])).toEqual(["plugin-files"]);
  });
});
