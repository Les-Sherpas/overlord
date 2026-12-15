/**
 * The chat's text classes, on the Reading setting's tokens (`index.css`, `.reading`). Sizes are arbitrary lengths, not a
 * `text-chat` theme size: `cn` would read an unknown `text-*` as a colour and drop it against `text-muted-foreground`.
 */

/** Body text: the reading face, the chat size and its line height (16 px / 1.6 by default). */
export const CHAT_TEXT = "chat-face text-(length:--chat-text) leading-(--chat-leading)";

/**
 * The composer's text, shared by its textarea and the chips' layer drawn over it, which must set the same lines: the
 * chat size, never under 16 px on a touch screen. It is set in the mono, like a shell's prompt, where the replies above
 * it stay in the reading face. `data-chat-text` on the textarea exempts it from the global 16 px
 * rule for fields.
 */
export const COMPOSER_TEXT = "font-mono text-(length:--composer-text) leading-(--chat-leading)";

/** A card in the chat's log (an ask, an approval): a bordered block at reading measure, in the label size. */
export const CHAT_CARD =
  "flex min-w-0 max-w-(--measure) flex-col gap-3 rounded-lg border bg-card px-4 py-3 text-(length:--chat-label)";
