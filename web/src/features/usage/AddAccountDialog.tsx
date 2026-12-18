import type { MimicAccounts } from "@overlord/core/usage/accounts";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Input } from "@/components/atoms/Input";
import { Label } from "@/components/atoms/Label";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/molecules/Dialog";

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
          <DialogTitle>Add a Mimic account</DialogTitle>
          <DialogDescription>
            Sign in to the Anthropic account in a new tab. The page ends on a code: paste it here
            and Mimic adds the account to its pool.
          </DialogDescription>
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
              The sign-in page opened in a new tab.{" "}
              <a
                className="text-primary underline-offset-4 hover:underline"
                href={signIn.url}
                rel="noopener noreferrer"
                target="_blank"
              >
                Open it again
              </a>
            </p>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="mimic-sign-in-code">Code</Label>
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
              <Label htmlFor="mimic-sign-in-label">Name</Label>
              <Input
                autoComplete="off"
                id="mimic-sign-in-label"
                maxLength={200}
                onChange={(e) => setLabel(e.target.value)}
                placeholder="Anthropic"
                value={label}
              />
              <span className="text-muted-foreground text-xs">
                How the account shows in this list. Optional.
              </span>
            </div>
          </form>
        ) : null}
        {accounts.signInFailure === null ? null : <ErrorLine>{accounts.signInFailure}</ErrorLine>}
        <DialogFooter>
          {/* Keyed apart: one element reused would become the submit button before the start click's default action. */}
          {signIn.step === "code" ? (
            <Button disabled={accounts.finishing} form="mimic-sign-in" key="finish" type="submit">
              {accounts.finishing ? "Adding…" : "Add account"}
            </Button>
          ) : (
            <Button disabled={accounts.starting} key="start" onClick={accounts.startSignIn}>
              {accounts.starting ? "Opening…" : "Open the sign-in page"}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
