import { googleStartUrl, pasteCallback, SessionGone } from "@overlord/api/auth";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useSession } from "@overlord/core/auth/hooks";
import { explainAuth, explainSlug } from "@overlord/core/auth/trouble";
import { sameOrigin } from "@overlord/core/redirect";
import { word } from "@overlord/core/vocab";
import { useMutation } from "@tanstack/react-query";
import { getRouteApi, Link, useRouter } from "@tanstack/react-router";
import { useEffect, useId, useRef, useState } from "react";
import { Gate } from "@/components/page/Gate";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Spinner } from "@/components/ui/spinner";
import {
  ACTION,
  ACTION_LINK,
  Busy,
  SECONDARY_LINK,
  Trouble,
  WaitingButton,
} from "@/features/auth/GateParts";

const route = getRouteApi("/login");

/** overlordd's refusal when its allowlist names no one: no Google account can sign in, whoever tries. */
const DISABLED = "disabled";

export function LoginPage() {
  const search = route.useSearch();
  const router = useRouter();
  const target = sameOrigin(search.redirect, window.location.origin);
  const fresh = search.fresh === true;
  const me = useSession();
  // `replace`: Back from the page signed in to must not land on this card again.
  const leave = () => router.history.replace(target);
  const signedIn = me.data !== undefined;
  if (me.isPending) {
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
  if (signedIn && !fresh) {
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
  // Google's leg is a full navigation: overlordd answers it with the session and a redirect to `target`.
  const start = googleStartUrl(target === "/" ? undefined : target);
  if (search.error === DISABLED) {
    return <NoOneAllowed key="disabled" start={start} />;
  }
  // The refusal overlordd sent this page back with comes first; without one, an overlordd that is down shows.
  const shown =
    search.error === undefined
      ? me.error === null || me.error instanceof SessionGone
        ? null
        : explainAuth(me.error)
      : explainSlug(search.error);
  return (
    <Gate
      key="sign-in"
      description={
        fresh
          ? "This step needs a sign-in from the last five minutes. Sign in with your Google account."
          : "Sign in with the Google account this Overlord lets in."
      }
      title={fresh ? "Sign in again" : "Sign in"}
    >
      <a className={ACTION_LINK} href={start}>
        Sign in with Google
      </a>
      {shown === null ? null : <Trouble trouble={shown} />}
      <Paste leave={leave} />
    </Gate>
  );
}

/**
 * The allowlist is empty, so Google's answer is refused whoever signs in: the fix is overlordd's config, and the way
 * back is the same sign-in once it names someone.
 */
function NoOneAllowed({ start }: { readonly start: string }) {
  const workspace = word(NO_VOCAB, "overlord");
  return (
    <Gate
      description={`This ${workspace} has no passkey yet: it is new, or an upgrade asked for the passkey to be made again. Create one with the setup token the Mac app opens it with.`}
      footer={<p>No token? Quit and reopen the Mac app: it opens the setup page with it.</p>}
      title="Create your first passkey"
    >
      <a className={ACTION_LINK} href={start}>
        Sign in with Google
      </a>
    </Gate>
  );
}

/**
 * The way in from a browser Google cannot hand back to: overlordd's return address is on the computer it runs on
 * (`127.0.0.1`), so on a phone or another computer that page never loads. Its address still carries Google's answer,
 * and pasted here it signs this browser in. Folded behind its own action: most sign-ins never need it.
 */
function Paste({ leave }: { readonly leave: () => void }) {
  const [open, setOpen] = useState(false);
  const formId = useId();
  if (!open) {
    return (
      <Button
        aria-controls={formId}
        aria-expanded={false}
        className={ACTION}
        onClick={() => setOpen(true)}
        size="lg"
        variant="outline"
      >
        Signing in from a phone or another computer?
      </Button>
    );
  }
  return <PasteForm id={formId} leave={leave} />;
}

function PasteForm({ id, leave }: { readonly id: string; readonly leave: () => void }) {
  const { queryClient } = route.useRouteContext();
  const fieldId = useId();
  const hintId = useId();
  const troubleId = useId();
  const field = useRef<HTMLInputElement>(null);
  const [url, setUrl] = useState("");
  const paste = useMutation({
    mutationFn: (pasted: string) => pasteCallback(queryClient, pasted),
    onSuccess: leave,
  });
  // Opened by its own click: the field takes focus, so the paste goes straight in.
  useEffect(() => field.current?.focus(), []);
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
