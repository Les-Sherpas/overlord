import type { MimicAccounts } from "@overlord/core/usage/accounts";
import { useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { usageText } from "./usage.i18n";

/**
 * Adding a Mimic account: the sign-in page opens in a new tab; it ends on a code, pasted here with an optional name, and
 * Mimic adds the account to its pool.
 */
export function AddAccountDialog({ accounts }: { readonly accounts: MimicAccounts }) {
  const { signIn } = accounts;
  const [code, setCode] = useState("");
  const [label, setLabel] = useState("");
  return (
    <Dialog
      onOpenChange={(open) => {
        if (!open) {
          setCode("");
          setLabel("");
          accounts.closeSignIn();
        }
      }}
      open={signIn.step !== "closed"}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{usageText("addMimicAccount")}</DialogTitle>
          <DialogDescription>{usageText("addMimicAccountDescription")}</DialogDescription>
        </DialogHeader>
        {signIn.step === "code" ? (
          <form
            className="flex flex-col gap-3"
            id="mimic-sign-in"
            onSubmit={(e) => {
              e.preventDefault();
              accounts.finishSignIn(code, label);
            }}
          >
            <p className="text-muted-foreground text-sm">
              {usageText("signInOpened")}{" "}
              <a
                className="text-primary underline-offset-4 hover:underline"
                href={signIn.url}
                // i18n-ignore: link relations
                rel="noopener noreferrer"
                target="_blank"
              >
                {usageText("openAgain")}
              </a>
            </p>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="mimic-sign-in-code">{usageText("code")}</Label>
              <Input
                autoComplete="off"
                className="font-mono"
                id="mimic-sign-in-code"
                onChange={(e) => setCode(e.target.value)}
                spellCheck={false}
                value={code}
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="mimic-sign-in-label">{usageText("name")}</Label>
              <Input
                autoComplete="off"
                id="mimic-sign-in-label"
                maxLength={200}
                onChange={(e) => setLabel(e.target.value)}
                // i18n-ignore: a provider's name
                placeholder="Anthropic"
                value={label}
              />
              <span className="text-muted-foreground text-xs">{usageText("labelHint")}</span>
            </div>
          </form>
        ) : null}
        {accounts.signInFailure === null ? null : <ErrorLine>{accounts.signInFailure}</ErrorLine>}
        <DialogFooter>
          {/* Keyed apart: one element reused would become the submit button before the start click's default action. */}
          {signIn.step === "code" ? (
            <Button disabled={accounts.finishing} form="mimic-sign-in" key="finish" type="submit">
              {usageText(accounts.finishing ? "adding" : "addAccount")}
            </Button>
          ) : (
            <Button disabled={accounts.starting} key="start" onClick={accounts.startSignIn}>
              {usageText(accounts.starting ? "opening" : "openSignIn")}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
