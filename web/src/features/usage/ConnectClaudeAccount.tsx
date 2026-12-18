import { useMimicSignIn } from "@overlord/core/usage/accounts";
import { useId, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Input } from "@/components/atoms/Input";
import { Label } from "@/components/atoms/Label";
import { openLoginTab } from "@/lib/loginTab";

/**
 * Mimic answers but has no Claude account: the sign-in page opens in a new tab, ends on a `<code>#<state>`, pasted here,
 * and Mimic adds the account. A group, not a form: the setup page holds it inside its own form, so Connect is a plain
 * button and Enter in the code field connects here. Once the account is in, Mimic's state is read again and the
 * caller stops drawing this.
 */
export function ConnectClaudeAccount({ project }: { readonly project: string }) {
  const flow = useMimicSignIn(project, openLoginTab);
  const [code, setCode] = useState("");
  const headingId = useId();
  const codeId = useId();
  const finish = () => {
    if (!flow.finishing) {
      flow.finishSignIn(code, "");
    }
  };
  return (
    <fieldset aria-labelledby={headingId} className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h3 className="font-medium" id={headingId}>
          Connect your Claude account
        </h3>
        <p className="max-w-measure text-pretty text-muted-foreground text-sm">
          Mimic answers, but has no Claude account to make model calls with. Sign in to one in a new
          tab; the page ends on a code to paste here.
        </p>
      </div>
      {flow.signIn.step === "code" ? (
        <div className="flex flex-col gap-1.5">
          <Label htmlFor={codeId}>Code</Label>
          <div className="flex items-center gap-2">
            <Input
              autoComplete="off"
              className="min-w-0 flex-1 font-mono"
              id={codeId}
              onChange={(e) => setCode(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  finish();
                }
              }}
              placeholder="code#state"
              spellCheck={false}
              value={code}
            />
            <Button disabled={flow.finishing} focusableWhenDisabled onClick={finish} type="button">
              {flow.finishing ? "Connecting…" : "Connect"}
            </Button>
          </div>
          <p className="text-muted-foreground text-xs">
            The sign-in page opened in a new tab.{" "}
            <a
              className="text-primary underline-offset-4 hover:underline"
              href={flow.signIn.url}
              rel="noopener noreferrer"
              target="_blank"
            >
              Open it again
            </a>
          </p>
        </div>
      ) : (
        <Button
          className="self-start"
          disabled={flow.starting}
          focusableWhenDisabled
          onClick={flow.startSignIn}
          type="button"
        >
          {flow.starting ? "Opening…" : "Open the sign-in page"}
        </Button>
      )}
      {flow.signInFailure === null ? null : <ErrorLine>{flow.signInFailure}</ErrorLine>}
    </fieldset>
  );
}
