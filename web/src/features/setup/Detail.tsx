import { setupPageText } from "./setup.i18n";

/** The server's own words, folded under "Technical detail" so a sentence in plain words can lead. */
export function TechnicalDetail({ text }: { readonly text: string }) {
  return (
    <details>
      <summary className="w-fit cursor-pointer py-1 text-muted-foreground text-xs underline-offset-3 hover:underline pointer-coarse:py-3.5">
        {setupPageText("technicalDetail")}
      </summary>
      <p className="mt-1 text-pretty font-mono text-muted-foreground text-xs [overflow-wrap:anywhere]">
        {text}
      </p>
    </details>
  );
}
