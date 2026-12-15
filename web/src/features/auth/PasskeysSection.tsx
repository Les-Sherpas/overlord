import { usePasskeys } from "@overlord/api/auth/passkeys";
import { messageOf } from "@overlord/api/errors";
import { NO_VOCAB } from "@overlord/api/vocab";
import { LOCALE, msOf } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { Link, useLocation } from "@tanstack/react-router";
import { buttonVariants } from "@/components/ui/button";
import { Callout } from "@/features/settings/Callout";

/** The day a passkey was added (`Dec 15, 2026`). */
const ADDED_DAY = new Intl.DateTimeFormat(LOCALE, {
  day: "numeric",
  month: "short",
  year: "numeric",
});

/**
 * The passkeys that sign in to this workspace, and the way to add one (for the owner's phone, or another computer). The
 * add page comes back here after.
 */
export function PasskeysSection() {
  const passkeys = usePasskeys();
  const here = useLocation().href;
  const workspace = word(NO_VOCAB, "overlord");
  return (
    <div className="flex flex-col gap-2">
      <p className="max-w-[75ch] text-muted-foreground text-sm text-pretty">
        {`Each passkey signs in to this ${workspace}. Add one to sign in from your phone or another computer.`}
      </p>
      {passkeys.isError ? (
        <Callout title="Passkeys not read" tone="fault">
          {messageOf(passkeys.error)}
        </Callout>
      ) : passkeys.data === undefined ? (
        <p className="text-muted-foreground text-sm">Reading the passkeys…</p>
      ) : (
        <ul className="flex flex-col divide-y">
          {passkeys.data.map((passkey) => (
            <li className="flex items-baseline justify-between gap-4 py-2 text-sm" key={passkey.id}>
              <span>
                Added{" "}
                <time dateTime={new Date(msOf(passkey.createdTs)).toISOString()}>
                  {ADDED_DAY.format(msOf(passkey.createdTs))}
                </time>
              </span>
              <span className="truncate font-mono text-muted-foreground text-xs" title={passkey.id}>
                {passkey.id.slice(0, 12)}
              </span>
            </li>
          ))}
        </ul>
      )}
      <div>
        <Link
          className={buttonVariants({ size: "sm", variant: "outline" })}
          search={{ redirect: here }}
          to="/enroll"
        >
          Add a passkey
        </Link>
      </div>
    </div>
  );
}
