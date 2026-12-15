import { AuthUnreadable, enrollmentQuery, register, signIn } from "@overlord/api/auth";
import { markEnrolled, recheckEnrollment } from "@overlord/api/auth/enrollment";
import { NO_VOCAB } from "@overlord/api/vocab";
import { usePasskeyStep, useSession } from "@overlord/core/auth/hooks";
import { ADD_PASSKEY, FIRST_PASSKEY } from "@overlord/core/auth/passkeyModes";
import { explainAuth, isEnrolledRefusal, isWrongToken } from "@overlord/core/auth/trouble";
import { sameOrigin } from "@overlord/core/redirect";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useRouter } from "@tanstack/react-router";
import { Check } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { z } from "zod";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Spinner } from "@/components/ui/spinner";
import {
  ACTION_LINK,
  Busy,
  CancelButton,
  Gate,
  INLINE_LINK,
  PasskeyButton,
  SECONDARY_LINK,
  Trouble,
} from "@/features/auth/Gate";
import { postNotice } from "@/features/notify/notify";

export const Route = createFileRoute("/enroll")({
  validateSearch: z.object({ redirect: z.string().optional().catch(undefined) }),
  component: Enroll,
});

/** The setup token the address's fragment carries, which no request sends; empty when it has none. */
function fragmentToken(): string {
  return new URLSearchParams(window.location.hash.slice(1)).get("token") ?? "";
}

/** The fragment's token, dropped from the address bar so it is not left in history. */
function takeFragmentToken(): string {
  const token = fragmentToken();
  if (token !== "") {
    window.history.replaceState(null, "", window.location.pathname + window.location.search);
  }
  return token;
}

/**
 * The setup token, from the address on load and from any link opened while the page shows. `fromLink`: the Mac
 * app's link brought it, so there is nothing to type.
 */
function useFragmentToken() {
  const [token, setToken] = useState(() => {
    const read = fragmentToken();
    return { fromLink: read !== "", value: read };
  });
  // The token read on load leaves the address once the page is up; a link opened while this page is already showing
  // changes only the fragment: take that token too.
  useEffect(() => {
    takeFragmentToken();
    const onHash = () => {
      const fresh = takeFragmentToken();
      if (fresh !== "") {
        setToken({ fromLink: true, value: fresh });
      }
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);
  return [token, (value: string) => setToken({ fromLink: false, value })] as const;
}

function Enroll() {
  const search = Route.useSearch();
  const me = useSession();
  const enrollment = useQuery(enrollmentQuery);
  const target = sameOrigin(search.redirect, window.location.origin);
  // Where a sign-in sent from this page comes back to: here, still headed for `target`.
  const back = target === "/" ? "/enroll" : `/enroll?redirect=${encodeURIComponent(target)}`;
  const signedIn = me.data !== undefined;
  if (me.isPending || (!signedIn && enrollment.isPending)) {
    return (
      <Gate description="Checking whether this browser is signed in…" title="Add a passkey">
        <Spinner aria-hidden="true" className="text-muted-foreground" />
      </Gate>
    );
  }
  // An unreadable answer counts as open: the form then learns the truth from overlordd's refusal.
  const enrolled = enrollment.data?.open === false;
  return <AddPasskey back={back} enrolled={enrolled} signedIn={signedIn} target={target} />;
}

/**
 * Two cases, told apart by the session: signed in, this browser adds another passkey (overlordd wants that sign-in
 * recent); signed out, it makes the first one with the setup token the Mac app's link carries. Registering does not
 * log in, so the first passkey then signs in with its own click: a cancelled sign-in never reads as a failed save.
 * Signed out on an Overlord that already has a passkey (`enrolled`, and with no token from the Mac app), or once overlordd
 * says so, the page offers the sign-in instead of a form that can only be refused.
 */
function AddPasskey({
  back,
  enrolled,
  signedIn,
  target,
}: {
  readonly back: string;
  readonly enrolled: boolean;
  readonly signedIn: boolean;
  readonly target: string;
}) {
  const router = useRouter();
  const [token, setToken] = useFragmentToken();
  const troubleId = useId();
  const mode = signedIn ? ADD_PASSKEY : FIRST_PASSKEY;
  const typed = token.value.trim();
  const { queryClient } = Route.useRouteContext();
  const add = usePasskeyStep(
    (signal) => register(mode.firstPasskey && typed !== "" ? typed : null, signal),
    () => {
      markEnrolled(queryClient);
      if (signedIn) {
        postNotice({
          area: "Account",
          kind: "success",
          title: "Passkey added. You can sign in with it from now on.",
        });
        router.history.replace(target);
      }
    },
    // A failure may still have saved one (an unreadable answer): ask overlordd again.
    () => void recheckEnrollment(queryClient),
  );
  const unreadable = add.error instanceof AuthUnreadable ? add.error : null;
  if (!signedIn && (add.done || unreadable?.mayHaveSaved === true)) {
    return <SignInWithNew target={target} uncertain={!add.done} />;
  }
  if (!signedIn && (isEnrolledRefusal(add.error) || (enrolled && token.value === ""))) {
    return <SignInToAdd back={back} replaced={add.isError} />;
  }
  const trouble = add.isError && !add.waiting ? explainAuth(add.error, mode.step) : null;
  return (
    <Gate
      description={mode.description}
      footer={
        mode.firstPasskey && trouble?.signInFirst !== true ? (
          <p>
            Already have a passkey?{" "}
            <Link className={INLINE_LINK} search={{ redirect: back }} to="/login">
              Sign in
            </Link>{" "}
            first, then add another here.
          </p>
        ) : undefined
      }
      title={mode.title}
    >
      <form
        className="flex flex-col gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          add.start();
        }}
      >
        {mode.firstPasskey ? (
          <TokenField
            fromLink={token.fromLink}
            invalidBy={isWrongToken(add.error) ? troubleId : null}
            onChange={setToken}
            token={token.value}
          />
        ) : null}
        <Busy cancelled={add.cancelled} waiting={add.waiting} />
        {trouble?.signInFirst === true ? (
          // The way forward is a sign-in, not another try: it takes the button's place.
          <Link
            className={ACTION_LINK}
            search={mode.signIn.fresh ? { fresh: true, redirect: back } : { redirect: back }}
            to="/login"
          >
            {mode.signIn.label}
          </Link>
        ) : (
          <PasskeyButton cooling={add.cooling} type="submit" waiting={add.waiting}>
            {add.isError ? `${mode.action} again` : mode.action}
          </PasskeyButton>
        )}
        {add.waiting && !add.done ? <CancelButton onClick={add.cancel} /> : null}
        {trouble === null ? null : <Trouble id={troubleId} trouble={trouble} />}
      </form>
    </Gate>
  );
}

/**
 * The setup token's field; `invalidBy` names the message saying the token was refused. A token the Mac app's link
 * brought shows as received, with the field behind "Change", until overlordd refuses it.
 */
function TokenField({
  fromLink,
  invalidBy,
  onChange,
  token,
}: {
  readonly fromLink: boolean;
  readonly invalidBy: string | null;
  readonly onChange: (token: string) => void;
  readonly token: string;
}) {
  const fieldId = useId();
  const helpId = useId();
  const [editing, setEditing] = useState(false);
  if (fromLink && invalidBy === null && !editing) {
    return (
      <div className="flex items-center justify-between gap-2 text-sm">
        <p className="flex items-center gap-1.5">
          <Check aria-hidden="true" className="size-4 shrink-0 text-ok" />
          Setup token received from the Mac app.
        </p>
        <Button onClick={() => setEditing(true)} size="sm" variant="ghost">
          Change
        </Button>
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-1.5">
      <Label className="text-sm text-foreground" htmlFor={fieldId}>
        Setup token
      </Label>
      <Input
        aria-describedby={invalidBy === null ? helpId : `${helpId} ${invalidBy}`}
        aria-invalid={invalidBy !== null || undefined}
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        autoFocus={editing}
        className="font-mono"
        id={fieldId}
        onChange={(event) => onChange(event.target.value)}
        required
        spellCheck={false}
        value={token}
      />
      <p className="text-xs text-pretty text-muted-foreground" id={helpId}>
        The Mac app opens this page with it filled in. No token? Quit and reopen the Mac app.
      </p>
    </div>
  );
}

/**
 * Signed out on a workspace that already has a passkey: adding one starts with a sign-in. `replaced`: this card took the
 * form's place after overlordd refused it, so its heading takes focus.
 */
function SignInToAdd({ back, replaced }: { readonly back: string; readonly replaced: boolean }) {
  const workspace = word(NO_VOCAB, "overlord");
  return (
    <Gate
      description={`This ${workspace} already has a passkey. Sign in with it, then add another here.`}
      focusHeading={replaced}
      footer={<p>{`Setting up a new ${workspace}? Open this page from the Mac app.`}</p>}
      title="Sign in to add a passkey"
    >
      <Link className={ACTION_LINK} search={{ redirect: back }} to="/login">
        Sign in
      </Link>
    </Gate>
  );
}

/**
 * The first passkey is saved (or, `uncertain`, overlordd's answer to the save could not be read): one more prompt, which
 * this click starts, signs in with it. Its heading takes focus, so the save is read out.
 */
function SignInWithNew({
  target,
  uncertain,
}: {
  readonly target: string;
  readonly uncertain: boolean;
}) {
  const { queryClient } = Route.useRouteContext();
  const router = useRouter();
  const login = usePasskeyStep(
    (signal) => signIn(queryClient, { signal }),
    () => {
      postNotice({ area: "Account", kind: "success", title: "Passkey saved and signed in." });
      router.history.replace(target);
    },
  );
  const workspace = word(NO_VOCAB, "overlord");
  return (
    <Gate
      description={
        uncertain
          ? `The ${workspace}'s answer didn't come through as expected, so your passkey may already be saved. Sign in with it before creating another.`
          : "Your passkey is saved. Sign in with it once to open the app: your browser asks for it again."
      }
      focusHeading
      title={uncertain ? "Your passkey may be saved" : "Passkey saved"}
    >
      <Busy cancelled={login.cancelled} waiting={login.waiting} />
      <PasskeyButton cooling={login.cooling} onClick={login.start} waiting={login.waiting}>
        {login.isError ? "Sign in with it again" : "Sign in with it"}
      </PasskeyButton>
      {login.waiting && !login.done ? <CancelButton onClick={login.cancel} /> : null}
      {login.isError && !login.waiting ? (
        <>
          <Trouble trouble={explainAuth(login.error, "first-sign-in")} />
          <Link className={SECONDARY_LINK} search={{ redirect: target }} to="/login">
            Open the sign-in page
          </Link>
        </>
      ) : null}
    </Gate>
  );
}
