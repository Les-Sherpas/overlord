import { useState, useSyncExternalStore } from "react";
import { Button } from "@/components/atoms/Button";
import {
  canPromptInstall,
  isIos,
  isStandalone,
  promptInstall,
  subscribeInstallPrompt,
} from "@/pwa";

const TEXT = "max-w-measure text-muted-foreground text-sm text-pretty";

/**
 * Settings' Install app pane, the one place the app mentions installing: the browser's own install dialog where it
 * offered one (Chromium), the Share menu on an iPhone or iPad, the browser's menu elsewhere, and nothing to do once
 * the page already runs as the installed app.
 */
export function InstallApp() {
  const offered = useSyncExternalStore(subscribeInstallPrompt, canPromptInstall);
  const [declined, setDeclined] = useState(false);
  if (isStandalone()) {
    return <p className={TEXT}>Overlord is running as an installed app on this device.</p>;
  }
  let how: string;
  if (offered) {
    how = "Your browser can install it now.";
  } else if (isIos()) {
    how = "In Safari, tap Share, then Add to Home Screen.";
  } else {
    how =
      "Use your browser's install action: its menu, the install icon in the address bar, or File > Add to Dock in Safari on a Mac.";
  }
  return (
    <div className="flex flex-col items-start gap-3">
      <p className={TEXT}>
        {`Installed, Overlord opens in its own window and loads even when your Mac can't be reached. ${how}`}
      </p>
      {offered ? (
        <Button
          onClick={() => {
            void promptInstall().then((accepted) => setDeclined(!accepted));
          }}
          size="dense"
          variant="outline"
        >
          Install Overlord
        </Button>
      ) : null}
      {declined ? (
        <p className={TEXT} role="status">
          Not installed. Your browser's menu can still install it.
        </p>
      ) : null}
    </div>
  );
}
