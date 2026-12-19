import type { ReactNode } from "react";
import { InlineCode } from "@/components/atoms/InlineCode";

/** One inline span of a question's text: `code`, **bold**, *italic* or [label](https://…); nothing else is markup. */
const SPAN = /`([^`\n]+)`|\*\*([^*\n]+)\*\*|\*([^*\n]+)\*|\[([^\]\n]+)\]\((https:\/\/[^\s()]+)\)/gu;

/**
 * A question's line as text with its inline Markdown drawn as elements, never as HTML: a link opens only when it is an
 * https URL, anything else stays the characters it was written with.
 */
export function InlineText({ text }: { readonly text: string }) {
  const nodes: ReactNode[] = [];
  let from = 0;
  for (const hit of text.matchAll(SPAN)) {
    const at = hit.index;
    if (at > from) {
      nodes.push(text.slice(from, at));
    }
    const [, code, bold, italic, label, url] = hit;
    if (code !== undefined) {
      nodes.push(<InlineCode key={at}>{code}</InlineCode>);
    } else if (bold !== undefined) {
      nodes.push(
        <strong className="font-semibold" key={at}>
          {bold}
        </strong>,
      );
    } else if (italic !== undefined) {
      nodes.push(<em key={at}>{italic}</em>);
    } else if (label !== undefined && url !== undefined) {
      nodes.push(
        <a
          className="text-primary underline underline-offset-2"
          href={url}
          key={at}
          rel="noopener noreferrer"
          target="_blank"
        >
          {label}
        </a>,
      );
    }
    from = at + hit[0].length;
  }
  if (from < text.length) {
    nodes.push(text.slice(from));
  }
  return <>{nodes}</>;
}
