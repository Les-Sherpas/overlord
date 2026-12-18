import { client } from "@overlord/api/client/client.gen";
import { getApiLensesByIdRead } from "@overlord/api/client/sdk.gen";
import { messageOf } from "@overlord/api/errors";
import type { Lens } from "@overlord/api/lenses/query";
import { type LensRequest, lensApiPath } from "@overlord/core/lenses/bridge";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ActionCardBody } from "@/features/chat/ActionCardBody";

type Reply = (status: number, body: string) => void;
type Pending = { readonly request: LensRequest; readonly reply: Reply };

const text = (value: unknown): string =>
  typeof value === "string" ? value : value === undefined ? "" : JSON.stringify(value);

/** The user's own request, made with the web session once they allowed it. */
async function perform(
  request: LensRequest,
  path: string,
): Promise<{ status: number; body: string }> {
  try {
    const answered = await client.request({
      body: request.body,
      headers: request.body === undefined ? undefined : { "Content-Type": "application/json" },
      method: request.method as "POST",
      parseAs: "text",
      url: path,
    });
    return {
      body: text(answered.data ?? answered.error),
      status: answered.response?.status ?? 502,
    };
  } catch (thrown) {
    return { body: messageOf(thrown), status: 500 };
  }
}

/**
 * A lens's HTML in the sandboxed frame, with `overlord.get` and `overlord.call` in it. A GET goes through the lens's
 * read route (a token that reads the public API only). Any other method waits under the frame for the user's Allow: only
 * that click makes the request, and Deny answers the frame with a 403.
 */
export function LensFrame({
  lens,
  project,
  className,
}: {
  readonly lens: Lens;
  readonly project: string;
  readonly className?: string;
}) {
  const [pending, setPending] = useState<readonly Pending[]>([]);
  const settle = (item: Pending) => setPending((all) => all.filter((p) => p !== item));

  const onRequest = (request: LensRequest, reply: Reply) => {
    const path = lensApiPath(request.path, project);
    if (path === null) {
      reply(400, "a lens reaches the API only: the path starts with /api/");
      return;
    }
    if (request.method === "GET") {
      getApiLensesByIdRead({
        path: { id: lens.id },
        query: { path, project },
        throwOnError: true,
      }).then(
        (answered) => reply(answered.data.status, answered.data.body),
        (thrown) => reply(502, messageOf(thrown)),
      );
      return;
    }
    setPending((all) => [...all, { reply, request: { ...request, path } }]);
  };

  return (
    <>
      {lens.html === null ? (
        <p className="px-3 py-2 text-muted-foreground text-xs">Nothing to show yet.</p>
      ) : (
        <ActionCardBody
          className={className}
          html={lens.html}
          onRequest={onRequest}
          title={lens.title}
        />
      )}
      {pending.map((item) => (
        <fieldset
          className="flex flex-wrap items-center gap-2 border-border-faint border-t px-3 py-2 text-xs"
          key={item.request.call}
        >
          <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
            This lens wants to {item.request.method} {item.request.path}
          </span>
          <Button
            onClick={() => {
              settle(item);
              item.reply(403, "the user denied the request");
            }}
            size="xs"
            variant="outline"
          >
            Deny
          </Button>
          <Button
            onClick={() => {
              settle(item);
              void perform(item.request, item.request.path).then((done) =>
                item.reply(done.status, done.body),
              );
            }}
            size="xs"
          >
            Allow
          </Button>
        </fieldset>
      ))}
    </>
  );
}
