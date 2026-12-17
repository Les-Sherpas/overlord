import { CheckIcon, ChevronRightIcon, CopyIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useCopy } from "@/lib/copy";
import { notifyUiText } from "./notify.i18n";

/**
 * The raw text a notification keeps out of its body (overlordd's reason, a command, a stack): folded under Details,
 * monospace, at most 130px tall and scrolling, with a Copy button.
 */
export function Details({ text }: { readonly text: string }) {
  const { copied, copy } = useCopy(notifyUiText("copyFailed"));
  return (
    <details className="group/details col-span-full min-w-0">
      <summary className="inline-flex cursor-pointer list-none items-center gap-1 py-0.5 text-xs text-muted-foreground hover:text-foreground [&::-webkit-details-marker]:hidden">
        <ChevronRightIcon
          aria-hidden="true"
          className="size-3 transition-transform group-open/details:rotate-90"
        />
        {notifyUiText("details")}
      </summary>
      <div className="mt-1 flex items-start gap-1">
        <pre className="max-h-[130px] min-w-0 flex-1 overflow-auto rounded-md bg-muted p-2 font-mono text-xs leading-normal [overflow-wrap:anywhere] whitespace-pre-wrap">
          {text}
        </pre>
        <Button
          aria-label={notifyUiText(copied ? "copied" : "copyDetails")}
          onClick={() => copy(text)}
          size="icon"
          variant="ghost"
        >
          {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
        </Button>
      </div>
    </details>
  );
}
