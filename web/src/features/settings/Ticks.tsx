import { spans } from "@overlord/core/settings/prose";
import { InlineCode } from "@/components/atoms/InlineCode";

/** Setting text with what the daemon wrote between backticks set as code, not as raw backticks. */
export function Ticks({ text }: { readonly text: string }) {
  return spans(text).map((part, i) =>
    part.code ? (
      <InlineCode
        // The text is fixed for the row and the parts keep their order.
        // biome-ignore lint/suspicious/noArrayIndexKey: parts have no identity but their place
        key={i}
      >
        {part.text}
      </InlineCode>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: parts have no identity but their place
      <span key={i}>{part.text}</span>
    ),
  );
}
