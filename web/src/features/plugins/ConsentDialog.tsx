import { messageOf } from "@overlord/api/errors";
import { type PluginView, useAllowPlugin } from "@overlord/api/plugins/query";
import type { Vocab } from "@overlord/api/vocab";
import { consentLines } from "@overlord/core/plugins/consent";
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
import { pluginsText } from "./plugins.i18n";

const HEADING = "font-medium text-foreground text-sm";
const LIST = "m-0 flex list-none flex-col gap-1 p-0 text-sm";

function Section({
  children,
  title,
}: {
  readonly children: React.ReactNode;
  readonly title: string;
}) {
  return (
    <section className="flex flex-col gap-1.5">
      <h3 className={HEADING}>{title}</h3>
      {children}
    </section>
  );
}

/**
 * The confirmation a plugin needs before its screens run (README section 5): what it is, which screens it adds, every
 * permission with its exact accounts, paths and origins, and what it gives omp's sessions. Allow records the grant key
 * of the plugin as shown; when the plugin changed meanwhile the refusal is shown and the list read again.
 */
export function ConsentDialog({
  onOpenChange,
  open,
  plugin,
  vocab,
}: {
  readonly onOpenChange: (open: boolean) => void;
  readonly open: boolean;
  readonly plugin: PluginView;
  readonly vocab: Vocab;
}) {
  const allow = useAllowPlugin(plugin.id);
  const content = consentLines(plugin.permissions, plugin.components, vocab);
  return (
    <Dialog onOpenChange={onOpenChange} open={open}>
      <DialogContent className="max-h-[85vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{pluginsText("allowTitle", { name: plugin.name })}</DialogTitle>
          <DialogDescription>
            {pluginsText("version", { version: plugin.version })}
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-4">
          <Section title={pluginsText("screens")}>
            <ul className={LIST}>
              {plugin.screens.map((screen) => (
                <li key={screen.id}>{screen.title}</li>
              ))}
            </ul>
          </Section>
          {content.tiers.length === 0 ? (
            <p className="text-muted-foreground text-sm">{pluginsText("nothing")}</p>
          ) : (
            content.tiers.map(({ lines, tier }) => (
              <Section key={tier} title={tier}>
                <ul className={LIST}>
                  {lines.map((line) => (
                    <li key={line}>{line}</li>
                  ))}
                </ul>
              </Section>
            ))
          )}
          {content.components.length === 0 ? null : (
            <Section title={pluginsText("givesSessions")}>
              <ul className={LIST}>
                {content.components.map((line) => (
                  <li className="font-mono" key={line}>
                    {line}
                  </li>
                ))}
              </ul>
              <p className="text-muted-foreground text-sm">{content.componentsNote}</p>
            </Section>
          )}
          {allow.isError ? <ErrorLine muted>{messageOf(allow.error)}</ErrorLine> : null}
        </div>
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)} type="button" variant="outline">
            {pluginsText("cancel")}
          </Button>
          <Button
            disabled={allow.isPending}
            onClick={() => allow.mutate(plugin.grant_key, { onSuccess: () => onOpenChange(false) })}
            type="button"
          >
            {pluginsText("allow")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
