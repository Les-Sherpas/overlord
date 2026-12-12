import { spans } from "@overlord/core/settings/prose";

/** Setting text with what the daemon wrote between backticks set as code, not as raw backticks. */
export function Ticks({ text }: { readonly text: string }) {
  return spans(text).map((part, i) =>
    part.code ? (
      <code
        className="rounded-sm bg-muted px-1 py-px font-mono text-[0.92em] text-foreground [overflow-wrap:anywhere]"
        // The text is fixed for the row and the parts keep their order.
        // biome-ignore lint/suspicious/noArrayIndexKey: parts have no identity but their place
        key={i}
      >
        {part.text}
      </code>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: parts have no identity but their place
      <span key={i}>{part.text}</span>
    ),
  );
}
