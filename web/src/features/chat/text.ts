/**
 * The chat's text classes, on the Reading setting's tokens (`index.css`, `.reading`). Sizes are arbitrary lengths, not a
 * `text-chat` theme size: `cn` would read an unknown `text-*` as a colour and drop it against `text-muted-foreground`.
 */

/** Body text: the reading face, the chat size and its line height (15.3 px / 1.6 by default). */
export const CHAT_TEXT = "chat-face text-(length:--chat-text) leading-(--chat-leading)";

/**
 * The composer's text, shared by its textarea, the chips' layer and the ghost text drawn over it, which must set the
 * same lines: the chat's own size token and line height, on every screen, so what is typed is exactly as large as what
 * is read. It is set in the mono, like a shell's prompt, at the reading face's x-height (`composer-face`). Under 16 px
 * iOS Safari would zoom the page on focus; `lib/iosFocusZoom` stops that zoom instead of flooring this size, so
 * `data-chat-text` on the textarea exempts it from the global 16 px rule for fields.
 */
export const COMPOSER_TEXT = "composer-face text-(length:--chat-text) leading-(--chat-leading)";

/** A card in the chat's log (an ask, an approval): a bordered block at reading measure, in the label size. */
export const CHAT_CARD =
  "flex min-w-0 max-w-(--measure) flex-col gap-3 rounded-lg border bg-card px-4 py-3 text-(length:--chat-label)";
