import { COLOURS, type TokenLine } from "@overlord/core/files/highlight/protocol";

/** A line's tokens as spans coloured by the theme's `--hl-*` variables; foreground ones as bare text. */
export function Tokens({ line }: { readonly line: TokenLine }) {
  return line.map(([text, colour], i) =>
    colour === 0 ? (
      text
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: a token is its place in the line.
      <span key={i} style={{ color: `var(--hl-${COLOURS[colour] ?? "foreground"})` }}>
        {text}
      </span>
    ),
  );
}
