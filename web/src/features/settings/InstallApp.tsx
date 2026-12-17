import { useState, useSyncExternalStore } from "react";
import { Button } from "@/components/ui/button";
import {
  canPromptInstall,
  isIos,
  isStandalone,
  promptInstall,
  subscribeInstallPrompt,
} from "@/pwa";
import { installAppText } from "./InstallApp.i18n";

const TEXT = "max-w-[75ch] text-muted-foreground text-sm text-pretty";

/**
 * Settings' Install app pane, the one place the app mentions installing: the browser's own install dialog where it
 * offered one (Chromium), the Share menu on an iPhone or iPad, the browser's menu elsewhere, and nothing to do once
 * the page already runs as the installed app.
 */
export function InstallApp() {
  const offered = useSyncExternalStore(subscribeInstallPrompt, canPromptInstall);
  const [declined, setDeclined] = useState(false);
  if (isStandalone()) {
    return <p className={TEXT}>{installAppText("standalone")}</p>;
  }
  const how = installAppText(offered ? "offered" : isIos() ? "ios" : "menu");
  return (
    <div className="flex flex-col items-start gap-3">
      <p className={TEXT}>{installAppText("installed", { how })}</p>
      {offered ? (
        <Button
          onClick={() => {
            void promptInstall().then((accepted) => setDeclined(!accepted));
          }}
          size="sm"
          variant="outline"
        >
          {installAppText("install")}
        </Button>
      ) : null}
      {declined ? (
        <p className={TEXT} role="status">
          {installAppText("declined")}
        </p>
      ) : null}
    </div>
  );
}
