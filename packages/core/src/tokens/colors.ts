import type { TokenGroup } from "./declaration";

/** The terminal-console palette, light: a paper terminal, cool grey ground, ink text, one teal cursor colour. */
export const lightColors: readonly TokenGroup[] = [
  {
    values: {
      background: "rgb(233 235 239)",
      foreground: "rgb(22 26 33)",
      card: "rgb(249 250 251)",
      "card-foreground": "rgb(22 26 33)",
      popover: "rgb(252 252 253)",
      "popover-foreground": "rgb(22 26 33)",
      primary: "rgb(10 110 125)",
      "primary-foreground": "rgb(255 255 255)",
      secondary: "rgb(226 229 234)",
      "secondary-foreground": "rgb(22 26 33)",
      muted: "rgb(226 229 234)",
      "muted-foreground": "rgb(70 78 90)",
      "subtle-foreground": "rgb(94 103 115)",
      "surface-3": "rgb(216 220 227)",
      accent: "rgb(214 232 236)",
      "accent-foreground": "rgb(8 88 102)",
      "accent-border": "rgb(160 200 208)",
      destructive: "rgb(168 40 52)",
      "danger-soft": "rgb(250 228 230)",
      "danger-border": "rgb(232 176 182)",
      "danger-core": "rgb(205 70 82)",
      border: "rgb(200 205 213)",
      "border-faint": "rgb(222 226 231)",
      "border-strong": "rgb(165 172 183)",
      input: "rgb(200 205 213)",
    },
  },
  {
    comment:
      "A text field's own edge: 3:1 against the card it sits on (WCAG 1.4.11), where --input is decoration.",
    values: { field: "rgb(120 130 144)" },
  },
  { values: { ring: "rgb(10 110 125)" } },
  {
    comment:
      "Hover and tinted fills derived from the palette; declared per theme so they recompute from that theme's colours.",
    values: {
      "secondary-hover": "color-mix(in oklch, var(--secondary), var(--foreground) 5%)",
      "muted-hover": "color-mix(in oklch, var(--muted), var(--foreground) 5%)",
      "primary-tint": "oklch(from var(--primary) 0.93 calc(c * 0.4) h)",
      "primary-tint-hover": "oklch(from var(--primary) 0.88 calc(c * 0.5) h)",
    },
  },
  {
    comment: "The veil behind a dialog or a phone sheet.",
    values: { scrim: "rgb(22 26 33 / 0.4)" },
  },
  {
    values: {
      ok: "rgb(30 110 50)",
      "ok-soft": "rgb(222 241 226)",
      "ok-border": "rgb(160 208 170)",
      "ok-core": "rgb(52 160 80)",
      warn: "rgb(133 85 0)",
      "warn-soft": "rgb(250 238 210)",
      "warn-border": "rgb(228 202 140)",
      "warn-core": "rgb(206 140 20)",
      info: "rgb(30 90 170)",
      "info-soft": "rgb(222 235 252)",
      "info-border": "rgb(170 198 238)",
      "info-core": "rgb(64 130 220)",
      purple: "rgb(110 64 170)",
      "purple-soft": "rgb(238 230 250)",
      "purple-border": "rgb(210 192 238)",
    },
  },
  {
    comment: `The chat navigator's kinds (features/chat/navigator): the palette's own hues, so they follow \`.dark\` through the
tokens they name. Each mark reaches 4.5:1 on \`--reading\`, \`--background\` and \`--card\` in both themes; an update
is a quiet tick, its words in the foreground.`,
    values: {
      "nav-user": "var(--primary)",
      "nav-ask": "var(--warn)",
      "nav-decision": "var(--purple)",
      "nav-problem": "var(--destructive)",
      "nav-done": "var(--ok)",
      "nav-update": "color-mix(in srgb, var(--muted-foreground) 45%, transparent)",
    },
  },
  {
    values: {
      sidebar: "rgb(240 242 245)",
      "sidebar-foreground": "rgb(70 78 90)",
      "sidebar-accent": "rgb(214 232 236)",
      "sidebar-accent-foreground": "rgb(8 88 102)",
      "sidebar-border": "rgb(200 205 213)",
      "sidebar-ring": "rgb(10 110 125)",
    },
  },
  { values: { selection: "rgb(10 110 125 / 0.2)" } },
  {
    comment: `Syntax colours: Shiki's CSS-variables theme on the app's palette, so they follow \`.dark\` through the tokens they
name. Each reaches AA on \`bg-card\`, \`bg-muted\` and the \`:line\` tint in both themes.`,
    values: {
      "hl-foreground": "var(--foreground)",
      "hl-token-keyword": "var(--primary)",
      "hl-token-string": "var(--ok)",
      "hl-token-string-expression": "var(--ok)",
      "hl-token-comment": "var(--muted-foreground)",
      "hl-token-function": "var(--info)",
      "hl-token-constant": "var(--purple)",
      "hl-token-parameter": "var(--warn)",
      "hl-token-punctuation": "var(--foreground)",
      "hl-token-link": "var(--primary)",
    },
  },
  {
    comment: `The chat reads on a near-white paper with the palette's blue cast; links on it reach APCA Lc 87 (primary: 67),
code sits on a faint inset. Outside the chat, prose links and code keep the app's primary and muted.`,
    values: {
      reading: "rgb(251 251 252)",
      "reading-code": "rgb(236 238 242)",
      "reading-link": "rgb(8 88 102)",
      "prose-link": "var(--primary)",
      "prose-code": "var(--muted)",
    },
  },
];

/** The same layout with the semantic layer swapped; what it does not name keeps its light value. */
export const darkColors: readonly TokenGroup[] = [
  {
    comment:
      "Hover and tinted fills derived from the palette; declared per theme so they recompute from that theme's colours.",
    values: {
      "secondary-hover": "color-mix(in oklch, var(--secondary), var(--foreground) 5%)",
      "muted-hover": "color-mix(in oklch, var(--muted), var(--foreground) 5%)",
      "primary-tint": "oklch(from var(--primary) 0.3 calc(c * 0.4) h)",
      "primary-tint-hover": "oklch(from var(--primary) 0.35 calc(c * 0.5) h)",
    },
  },
  {
    values: {
      background: "rgb(14 16 20)",
      foreground: "rgb(212 217 225)",
      card: "rgb(26 29 36)",
      "card-foreground": "rgb(212 217 225)",
      popover: "rgb(30 34 42)",
      "popover-foreground": "rgb(212 217 225)",
      primary: "rgb(94 202 216)",
      "primary-foreground": "rgb(8 20 24)",
      secondary: "rgb(34 38 46)",
      "secondary-foreground": "rgb(212 217 225)",
      muted: "rgb(34 38 46)",
      "muted-foreground": "rgb(152 160 173)",
      "subtle-foreground": "rgb(125 134 148)",
      "surface-3": "rgb(44 49 58)",
      accent: "rgb(22 50 58)",
      "accent-foreground": "rgb(120 214 226)",
      "accent-border": "rgb(40 90 102)",
      destructive: "rgb(244 135 140)",
      "danger-soft": "rgb(56 28 32)",
      "danger-border": "rgb(100 48 54)",
      "danger-core": "rgb(232 96 104)",
      border: "rgb(44 49 58)",
      "border-faint": "rgb(32 36 43)",
      "border-strong": "rgb(66 73 86)",
      input: "rgb(44 49 58)",
      field: "rgb(110 120 135)",
      ring: "rgb(94 202 216)",
      scrim: "rgb(0 0 0 / 0.6)",
    },
  },
  {
    values: {
      ok: "rgb(138 214 144)",
      "ok-soft": "rgb(24 46 30)",
      "ok-border": "rgb(48 90 58)",
      "ok-core": "rgb(110 200 120)",
      warn: "rgb(236 196 110)",
      "warn-soft": "rgb(52 42 20)",
      "warn-border": "rgb(100 80 36)",
      "warn-core": "rgb(232 184 80)",
      info: "rgb(130 178 250)",
      "info-soft": "rgb(24 38 64)",
      "info-border": "rgb(50 76 120)",
      "info-core": "rgb(100 156 240)",
      purple: "rgb(204 168 244)",
      "purple-soft": "rgb(42 30 62)",
      "purple-border": "rgb(80 60 116)",
    },
  },
  {
    values: {
      sidebar: "rgb(18 20 25)",
      "sidebar-foreground": "rgb(152 160 173)",
      "sidebar-accent": "rgb(22 50 58)",
      "sidebar-accent-foreground": "rgb(120 214 226)",
      "sidebar-border": "rgb(36 40 48)",
      "sidebar-ring": "rgb(94 202 216)",
    },
  },
  { values: { selection: "rgb(94 202 216 / 0.24)" } },
  {
    values: {
      reading: "rgb(14 16 20)",
      "reading-code": "rgb(26 29 36)",
      "reading-link": "rgb(150 218 230)",
    },
  },
];
