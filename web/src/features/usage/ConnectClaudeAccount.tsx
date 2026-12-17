import { useMimicSignIn } from "@overlord/core/usage/accounts";
import { useId, useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { openLoginTab } from "@/lib/loginTab";
import { usageText } from "./usage.i18n";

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
          {usageText("connectTitle")}
        </h3>
        <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
          {usageText("connectHint")}
        </p>
      </div>
      {flow.signIn.step === "code" ? (
        <div className="flex flex-col gap-1.5">
          <Label htmlFor={codeId}>{usageText("code")}</Label>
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
              // i18n-ignore: the code's shape, as the sign-in page prints it
              placeholder="code#state"
              spellCheck={false}
              value={code}
            />
            <Button disabled={flow.finishing} focusableWhenDisabled onClick={finish} type="button">
              {usageText(flow.finishing ? "connecting" : "connect")}
            </Button>
          </div>
          <p className="text-muted-foreground text-xs">
            {usageText("signInOpened")}{" "}
            <a
              className="text-primary underline-offset-4 hover:underline"
              href={flow.signIn.url}
              // i18n-ignore: link relations
              rel="noopener noreferrer"
              target="_blank"
            >
              {usageText("openAgain")}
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
          {usageText(flow.starting ? "opening" : "openSignIn")}
        </Button>
      )}
      {flow.signInFailure === null ? null : <ErrorLine>{flow.signInFailure}</ErrorLine>}
    </fieldset>
  );
}
