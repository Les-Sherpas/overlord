import { enrollmentQuery, SessionGone, signIn } from "@overlord/api/auth";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useConditionalSignIn, usePasskeyStep, useSession } from "@overlord/core/auth/hooks";
import { explainAuth } from "@overlord/core/auth/trouble";
import { sameOrigin } from "@overlord/core/redirect";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useRouter } from "@tanstack/react-router";
import { useEffect, useId, useRef } from "react";
import { z } from "zod";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Spinner } from "@/components/ui/spinner";
import {
  ACTION_LINK,
  Busy,
  CancelButton,
  Gate,
  PasskeyButton,
  SECONDARY_LINK,
  Trouble,
} from "@/features/auth/Gate";
import { conditionalAvailable } from "@/lib/webauthn";

export const Route = createFileRoute("/login")({
  // `fresh`: the page that sent the owner here wants a new sign-in even though this browser has a session (overlordd
  // asks for one under five minutes old before adding a passkey).
  validateSearch: z.object({
    fresh: z.boolean().optional().catch(undefined),
    redirect: z.string().optional().catch(undefined),
  }),
  component: Login,
});

const DESCRIPTION = "Use the passkey saved on this device, or one synced from your Mac.";

function Login() {
  const { queryClient } = Route.useRouteContext();
  const search = Route.useSearch();
  const router = useRouter();
  const target = sameOrigin(search.redirect, window.location.origin);
  const fresh = search.fresh === true;
  const me = useSession();
  // A passkey-less Overlord (a fresh install, or an upgrade that cleared the passkeys) has no sign-in to offer: the
  // card offers the first passkey instead. An unreadable answer leaves the sign-in, whose own refusal then shows.
  const enrollment = useQuery(enrollmentQuery);
  const open = enrollment.data?.open === true;
  // `replace`: Back from the page signed in to must not land on this card again.
  const leave = () => router.history.replace(target);
  const signedIn = me.data !== undefined;
  const offerSignIn = !me.isPending && !enrollment.isPending && !open && (!signedIn || fresh);
  const autofill = useConditionalSignIn(queryClient, offerSignIn, leave, conditionalAvailable);
  const login = usePasskeyStep(
    (signal) => signIn(queryClient, { options: autofill.take(), signal }),
    leave,
    autofill.rearm,
  );
  if (me.isPending || (!signedIn && enrollment.isPending)) {
    return (
      <Gate
        description="Checking whether this browser is signed in…"
        key="checking"
        title="Sign in"
      >
        <Spinner aria-hidden="true" className="text-muted-foreground" />
      </Gate>
    );
  }
  if (signedIn && !fresh && !login.waiting) {
    return (
      // Each card has its own key: a swap remounts it, so focus held in the old one moves to the new heading.
      <Gate
        description="This browser already has a session."
        key="signed-in"
        title="You're signed in"
      >
        <Link className={ACTION_LINK} replace to={target}>
          {target === "/" ? "Open the app" : "Continue"}
        </Link>
        <Link className={SECONDARY_LINK} search={{ fresh: true, redirect: target }} to="/login">
          Sign in again
        </Link>
      </Gate>
    );
  }
  if (open && !signedIn) {
    return <FirstPasskey key="enroll" target={target} />;
  }
  // An overlordd that is down shows before the first click; once the owner tries, that attempt's own answer shows.
  const shown = login.isError
    ? login.error
    : (autofill.trouble ?? (me.error instanceof SessionGone ? null : me.error));
  return (
    <Gate
      key="sign-in"
      description={
        fresh
          ? "This step needs a sign-in from the last five minutes. Use the passkey saved on this device, or one synced from your Mac."
          : DESCRIPTION
      }
      footer={
        <>
          <p>No passkey yet? The Mac app sets up the first one.</p>
          <p>
            New device? On a device that's signed in, open Settings, then Passkeys, and add one.
          </p>
        </>
      }
      title={fresh ? "Sign in again" : "Sign in"}
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          login.start();
        }}
      >
        {autofill.available ? <AutofillField /> : null}
        <PasskeyButton cooling={login.cooling} type="submit" waiting={login.waiting}>
          {login.isError ? "Try the passkey again" : "Sign in with a passkey"}
        </PasskeyButton>
        {login.waiting && !login.done ? <CancelButton onClick={login.cancel} /> : null}
        <Busy cancelled={login.cancelled} waiting={login.waiting} />
        {shown === null || login.waiting ? null : (
          <Trouble trouble={explainAuth(shown, "sign-in")} />
        )}
      </form>
    </Gate>
  );
}

/** No passkey can sign in here yet: the way in is the first one, made with the Mac app's setup token. */
function FirstPasskey({ target }: { readonly target: string }) {
  const workspace = word(NO_VOCAB, "overlord");
  return (
    <Gate
      description={`This ${workspace} has no passkey yet: it is new, or an upgrade asked for the passkey to be made again. Create one with the setup token the Mac app opens it with.`}
      footer={<p>No token? Quit and reopen the Mac app: it opens the setup page with it.</p>}
      title="Create your first passkey"
    >
      <Link
        className={ACTION_LINK}
        search={target === "/" ? {} : { redirect: target }}
        to="/enroll"
      >
        Create a passkey
      </Link>
    </Gate>
  );
}

/**
 * The field a browser's passkey autofill hangs its suggestions on. On a desk it takes focus as it appears (when
 * nothing else has it), so the suggestions open at once; on a phone it waits for a tap, so no keyboard springs up.
 */
function AutofillField() {
  const id = useId();
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const idle = document.activeElement === null || document.activeElement === document.body;
    if (idle && window.matchMedia("(pointer: fine)").matches) {
      field.current?.focus();
    }
  }, []);
  return (
    <div className="flex flex-col gap-1.5">
      <Label className="text-sm text-foreground" htmlFor={id}>
        Passkey
      </Label>
      <Input
        autoCapitalize="off"
        autoComplete="username webauthn"
        autoCorrect="off"
        id={id}
        placeholder="Pick a saved passkey"
        ref={field}
        spellCheck={false}
      />
    </div>
  );
}
