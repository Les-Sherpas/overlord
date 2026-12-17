import { googleStartUrl, pasteCallback, SessionGone } from "@overlord/api/auth";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useSession } from "@overlord/core/auth/hooks";
import { type AuthTrouble, explainAuth, explainSlug } from "@overlord/core/auth/trouble";
import { sameOrigin } from "@overlord/core/redirect";
import { word } from "@overlord/core/vocab";
import { useMutation } from "@tanstack/react-query";
import { getRouteApi, Link, useRouter } from "@tanstack/react-router";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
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
import { authText } from "./auth.i18n";

const route = getRouteApi("/login");

const code = (inner: ReactNode) => <code>{inner}</code>;

/** overlordd's refusal when its allowlist names no one: no Google account can sign in, whoever tries. */
const DISABLED = "disabled";

/** overlordd's refusal when this install has no Google OAuth client of its own: sign-in is off until one is set. */
const UNCONFIGURED = "unconfigured";

/**
 * The words this card shows: overlordd's own refusal slug first, else the session check that failed for another
 * reason than no session.
 */
function troubleFor(slug: string | undefined, sessionError: unknown): AuthTrouble | null {
  if (slug !== undefined) {
    return explainSlug(slug);
  }
  if (sessionError === null || sessionError instanceof SessionGone) {
    return null;
  }
  return explainAuth(sessionError);
}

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
      <Gate description={authText("checking")} key="checking" title={authText("signIn")}>
        <Spinner aria-hidden="true" className="text-muted-foreground" />
      </Gate>
    );
  }
  if (signedIn && !fresh) {
    return (
      // Each card has its own key: a swap remounts it, so focus held in the old one moves to the new heading.
      <Gate description={authText("alreadySignedIn")} key="signed-in" title={authText("signedIn")}>
        <Link className={ACTION_LINK} replace to={target}>
          {authText(target === "/" ? "openApp" : "continue")}
        </Link>
        <Link className={SECONDARY_LINK} search={{ fresh: true, redirect: target }} to="/login">
          {authText("signInAgain")}
        </Link>
      </Gate>
    );
  }
  // Google's leg is a full navigation: overlordd answers it with the session and a redirect to `target`.
  const start = googleStartUrl(target === "/" ? undefined : target);
  if (search.error === DISABLED) {
    return <NoOneAllowed key="disabled" start={start} />;
  }
  if (search.error === UNCONFIGURED) {
    return <NoClient key="unconfigured" start={start} />;
  }
  // The refusal overlordd sent this page back with comes first; without one, an overlordd that is down shows.
  const shown = troubleFor(search.error, me.error);
  return (
    <Gate
      key="sign-in"
      description={authText(fresh ? "freshNeeded" : "signInHint")}
      title={authText(fresh ? "signInAgain" : "signIn")}
    >
      <a className={ACTION_LINK} href={start}>
        {authText("signInWithGoogle")}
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
      description={authText("noOneAllowed", { workspace })}
      footer={
        <p>
          {authText.rich("noOneAllowedFix", {
            // i18n-ignore: an env var name
            allow: () => <code>OVERLORD_AUTH_ALLOW</code>,
            code,
          })}
        </p>
      }
      title={authText("noOneAllowedTitle")}
    >
      <a className={ACTION_LINK} href={start}>
        {authText("signInWithGoogle")}
      </a>
    </Gate>
  );
}

/**
 * This install has no Google OAuth client of its own, so Google sign-in is off; the rest of Overlord still runs. The
 * fix is overlordd's config, as for the allowlist: this page cannot reach Settings before a sign-in.
 */
function NoClient({ start }: { readonly start: string }) {
  const workspace = word(NO_VOCAB, "overlord");
  return (
    <Gate
      description={authText("noClient", { workspace })}
      footer={
        <p>
          {authText.rich("noClientFix", {
            code,
            // i18n-ignore: env var names
            id: () => <code>OVERLORD_GOOGLE_CLIENT_ID</code>,
            // i18n-ignore: env var names
            sealed: () => <code>GOOGLE_CLIENT_SECRET</code>,
            // i18n-ignore: env var names
            secret: () => <code>OVERLORD_GOOGLE_CLIENT_SECRET</code>,
            strong: (inner) => <strong>{inner}</strong>,
          })}
        </p>
      }
      title={authText("noClientTitle")}
    >
      <a className={ACTION_LINK} href={start}>
        {authText("signInWithGoogle")}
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
  if (!open) {
    return (
      <Button className={ACTION} onClick={() => setOpen(true)} size="lg" variant="outline">
        {authText("phone")}
      </Button>
    );
  }
  return <PasteForm leave={leave} />;
}

function PasteForm({ leave }: { readonly leave: () => void }) {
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
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!paste.isPending) {
          paste.mutate(url.trim());
        }
      }}
    >
      <div className="flex flex-col gap-1.5">
        <Label className="text-sm text-foreground" htmlFor={fieldId}>
          {authText("pasteLabel")}
        </Label>
        <p className="text-xs text-pretty text-muted-foreground" id={hintId}>
          {authText.rich("pasteHint", { code })}
        </p>
        <Input
          aria-describedby={paste.isError ? `${hintId} ${troubleId}` : hintId}
          aria-invalid={paste.isError}
          autoCapitalize="off"
          autoComplete="off"
          autoCorrect="off"
          id={fieldId}
          inputMode="url"
          onChange={(event) => setUrl(event.target.value)}
          // i18n-ignore: a sample address, the same in every language
          placeholder="http://127.0.0.1:…/api/auth/google/callback?code=…"
          ref={field}
          required
          spellCheck={false}
          value={url}
        />
      </div>
      <WaitingButton waiting={paste.isPending}>
        {authText(paste.isPending ? "signingIn" : "finishSigningIn")}
      </WaitingButton>
      <Busy waiting={paste.isPending} />
      {paste.isError ? <Trouble id={troubleId} trouble={explainAuth(paste.error)} /> : null}
    </form>
  );
}
