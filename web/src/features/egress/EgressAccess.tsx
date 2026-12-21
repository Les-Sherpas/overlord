import {
  type EgressHost,
  type EgressSecret,
  egressAccessQuery,
  useForgetEgressSecret,
  useRevokeEgressHost,
} from "@overlord/api/egress/query";
import { messageOf } from "@overlord/api/errors";
import { sizeWords } from "@overlord/core/files/size";
import { useNow } from "@overlord/core/now";
import { useQuery } from "@tanstack/react-query";
import { ChevronRightIcon } from "lucide-react";
import { useState } from "react";
import { Age } from "@/components/atoms/Age";
import { Button } from "@/components/atoms/Button";
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/atoms/Collapsible";

const SECRET_STATE: Readonly<Record<EgressSecret["state"], string>> = {
  denied: "denied",
  granted: "allowed",
  pending: "waiting for your answer",
};

const callsWords = (calls: number) => `${calls} ${calls === 1 ? "call" : "calls"}`;

function HostRow({
  host,
  now,
  busy,
  onRevoked,
}: {
  readonly host: EgressHost;
  readonly now: number;
  readonly busy: boolean;
  readonly onRevoked: (revoked: boolean) => void;
}) {
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 py-1">
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
        <span className={host.revoked ? "text-muted-foreground line-through" : "text-foreground"}>
          {host.host}
        </span>
        <span className="text-muted-foreground tabular-nums">
          {" · "}
          {callsWords(host.calls)}
          {host.last_status === null ? " · no answer" : ` · ${host.last_status}`}
          {" · "}
          <Age at={host.last} now={now} />
          {" · "}
          {sizeWords(host.bytes)}
          {host.revoked ? " · revoked" : ""}
        </span>
      </span>
      <Button
        aria-label={host.revoked ? `Allow ${host.host} again` : `Revoke ${host.host}`}
        disabled={busy}
        onClick={() => onRevoked(!host.revoked)}
        size="inline"
        variant="ghost"
      >
        {host.revoked ? "Allow again" : "Revoke"}
      </Button>
    </li>
  );
}

function SecretRow({
  secret,
  busy,
  onRemove,
}: {
  readonly secret: EgressSecret;
  readonly busy: boolean;
  readonly onRemove: () => void;
}) {
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 py-1">
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
        <code className="text-foreground">{secret.ref}</code>
        <span className="text-muted-foreground">
          {` → ${secret.host} (${secret.placement}) · ${SECRET_STATE[secret.state]}`}
        </span>
      </span>
      <Button
        aria-label={`Remove ${secret.ref} for ${secret.host}`}
        disabled={busy}
        onClick={onRemove}
        size="inline"
        variant="ghost"
      >
        Remove
      </Button>
    </li>
  );
}

/**
 * What a lens or a plugin (`owner`: `lens:<id>` or `plugin:<id>`) reached outside overlordd: the hosts it called, each
 * with Revoke (its calls are refused) or Allow again, and the secrets it holds for them, each with Remove (its next use
 * asks again). It is a quiet "Network" line folded under the card, and nothing at all for one that never fetched.
 */
export function EgressAccess({
  project,
  owner,
  className,
}: {
  readonly project: string;
  readonly owner: string;
  readonly className?: string | undefined;
}) {
  const access = useQuery(egressAccessQuery(project, owner)).data;
  const revoke = useRevokeEgressHost(project, owner);
  const forget = useForgetEgressSecret(project, owner);
  const now = useNow();
  const [open, setOpen] = useState(false);
  if (access === undefined || (access.hosts.length === 0 && access.secrets.length === 0)) {
    return null;
  }
  const waiting = access.secrets.some((s) => s.state === "pending");
  const busy = revoke.isPending || forget.isPending;
  const failure = revoke.error ?? forget.error;
  return (
    <Collapsible className={className} onOpenChange={setOpen} open={open}>
      <CollapsibleTrigger className="flex min-h-6 items-center gap-1 rounded-md px-1 text-muted-foreground text-xs outline-none hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring pointer-coarse:min-h-11">
        <ChevronRightIcon
          aria-hidden="true"
          className={`size-4 transition-transform motion-reduce:transition-none ${open ? "rotate-90" : ""}`}
        />
        Network
        <span className="tabular-nums">{access.hosts.length}</span>
        {waiting ? <span className="text-warn">· waiting for you</span> : null}
      </CollapsibleTrigger>
      <CollapsibleContent>
        <div className="flex flex-col gap-1 px-1 pt-1 text-muted-foreground text-xs">
          {access.hosts.length === 0 ? null : (
            <ul aria-label="Hosts called" className="flex flex-col">
              {access.hosts.map((host) => (
                <HostRow
                  busy={busy}
                  host={host}
                  key={host.host}
                  now={now}
                  onRevoked={(revoked) => revoke.mutate({ host: host.host, revoked })}
                />
              ))}
            </ul>
          )}
          {access.secrets.length === 0 ? null : (
            <ul aria-label="Secrets used" className="flex flex-col">
              {access.secrets.map((secret) => (
                <SecretRow
                  busy={busy}
                  key={`${secret.ref} ${secret.host}`}
                  onRemove={() => forget.mutate({ host: secret.host, ref: secret.ref })}
                  secret={secret}
                />
              ))}
            </ul>
          )}
          {failure === null ? null : (
            <p className="text-destructive" role="alert">
              It could not be changed: {messageOf(failure)}
            </p>
          )}
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}
