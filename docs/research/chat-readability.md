# Making Overlord's chat comfortable to read: typeface, size, measure, spacing, contrast

Research report, 2026-12-01. Ticket `chat-readability-research`. Question asked (the user): *how to make Overlord's chat much better at readability and comfort: what typeface, what size, what width, spaces, margins, everything.*

Restated: for the agent chat in `web/` (message list, user bubbles, agent markdown, tool rows, composer), on desktop (side panel open and closed) and phone (PWA), in light and dark themes, which typographic values should change, by how much, and in what order, with each value backed by a primary source and checked against what the app renders today.

Object of study: `main` at `4d4e7e6d` (v1.10.0). Every "today" number below was measured in Chromium (Playwright 1.65.1) on three real long conversations replayed through the fake overlordd (`just web-fake`), not read off the source. Every "after" number was measured on a throwaway prototype of the spec, on local branch `proto/chat-readability` at `af4ee4f3` (not pushed, not for merge): the CSS/TSX diff, the `readability` fake scenario with the three transcripts, and `web/e2e/fake/readability-shots.ts`.

---

## Answer

The chat's single biggest readability defect is its **line length**. Agent prose has no maximum width: its column is the pane minus side padding, so on an agent page it sets **111–144 characters per line** at 1280–1920 px wide (measured), against a 45–90 range in [Butterick](https://practicaltypography.com/line-length.html), 45–75 with 66 ideal in [Bringhurst via webtypography.net](http://webtypography.net/2.1.2), and "no more than 80 characters" in [WCAG 2.2 SC 1.4.8](https://www.w3.org/WAI/WCAG22/Understanding/visual-presentation). Second is its **size**: body text is 14 px, below Butterick's 15–25 px on screen ([Point size](https://practicaltypography.com/point-size.html)) and the 16 px body that GitHub, Material 3 and Wikipedia ship; Rello et al. measured readability and comprehension improving up to 18 pt in a 104-participant eye-tracking study ([CHI 2016](https://www.pielot.org/pubs/Rello2016-Fontsize.pdf)). Code is worse: 12 px blocks, 11.9 px inline.

Recommendation, in order of impact per effort (details in [Ranked changes](#ranked-changes) and [Spec](#spec)):

1. **Cap the reading column at 36 em** (≈ 64–67 characters per line in Geist at 16 px, measured), centred in the pane, with the agent's avatar in a 2.5 rem hanging gutter; let **code and tables widen to 56 em** to the right.
2. **Raise chat text to 16 px / 1.6** (prose, user bubbles, composer), code to 14 px / 1.6, tables to 15 px.
3. **Give paragraphs and lists a 1 em rhythm** and make headings bigger than body (20 px / 17 px) now that body is 16 px.
4. **Move the chat onto a lighter reading surface** (`#F8F9FB` in light) and give links their own darker token: link text today is APCA Lc 67 on the light background, under the Lc 75 body minimum ([APCA Bronze](https://readtech.org/ARC/tests/bronze-simple-mode/)); the spec brings it to Lc 87 (light) and Lc −79 (dark).
5. **Keep Geist and Geist Mono.** They are already loaded (29 KB + 23 KB latin woff2, OFL), have a large x-height (0.53 em) and tabular figures, and cover French. No candidate measured better enough to pay a font swap; the measurable win is a **reading-font setting** (Geist / Atkinson Hyperlegible Next / a serif), because the best font differs per reader by up to 35% in reading speed ([Wallace et al., TOCHI 2022](https://dl.acm.org/doi/10.1145/3502222)).
6. **Add comfort settings** (text size S/M/L, width narrow/normal/wide) on the same tokens, all in `rem`, so browser and OS text-size settings keep working.

The prototype of items 1–4 passes reflow at 320 px, the WCAG 1.4.12 text-spacing override and 200% zoom with no horizontal page scroll and no clipped text (measured, see [Verification](#verification)).

_Screenshots for this document stay in the repository's private archive._

---

## Findings

### 1. What the chat renders today (measured)

Method: scenario `readability` seeds three real conversations taken from this machine's omp sessions: the lead's English design answer on deterministic pipelines (headings, nested lists, a table, inline code), a French source audit (a 9-row table, accents, `«»`, long URLs) and a PR-review report (a 5-column findings table). `web/e2e/fake/readability-shots.ts` (prototype branch) loads each chat, scrolls to the last long reply and reads computed styles. Characters per line = paragraph text length ÷ rendered lines, over paragraphs of 3+ lines.

Table 1. Today's chat typography (`main` 4d4e7e6d).

| Element | Source | Computed |
|---|---|---|
| Font | `index.css:16-17` | Geist Variable; mono Geist Mono Variable (fontsource 5.3.0) |
| Agent prose | `Message.tsx:195` `text-sm leading-relaxed` | 14 px / 22.75 px (1.625), weight 400 |
| User bubble | `Message.tsx:166` | 14 px, `max-w-[min(85%,48rem)]` |
| Paragraph gap | `Markdown.tsx:101` `my-2` | 8 px |
| List item gap | `my-0.5` | 2 px |
| `#`/`##` heading | `text-base font-semibold` | 16 px, 2 px larger than body |
| `###` heading | `font-semibold` | 14 px, same size as body |
| Inline code | `text-[0.85em]` | 11.9 px on `bg-muted` |
| Code block | `text-xs` | 12 px / 16 px (1.33) |
| Table | `text-sm` | 14 px, cells `px-2 py-1` |
| Tool row, thinking | `ToolCall.tsx:27`, `Thinking.tsx:8` | 12 px |
| Composer | `Composer.tsx:535` | 14 px (16 px on touch, `index.css` iOS rule) |
| Column | `Transcript.tsx:139` | no max width; `sm:px-4 lg:px-10 2xl:px-24` |

Table 2. Measured measure (characters per line, median / max) and column width.

| Viewport | Agent page | Lead page (brief panel open) | Phone 390 |
|---|---|---|---|
| 1280 × 800 | 872 px · **111–114 / 129** | 520 px · 67 / 73 | — |
| 1440 × 900 | 1032 px · **129 / 144** | 680 px · 84 / 100 | — |
| 1920 × 1080 | 1400 px · **144 / 144** | 1048 px · **125** | — |
| 390 × 844 | — | — | 318 px · 42 / 48 |

So the measure depends on which page and whether the brief panel is open: it is comfortable by accident on the lead page at 1280 and twice the recommended length on any agent page.

Table 3. Contrast of today's tokens: WCAG 2.x ratio and APCA Lc (APCA-W3 0.0.98G-4g, computed by the script in [Verification](#verification); sanity check: `#888` on `#fff` gives Lc 63.06, matching the published 63.1).

| Pair | Light | Dark |
|---|---|---|
| `foreground` on `background` (body text) | 11.64:1 · Lc 86.4 | 13.66:1 · Lc −94.7 |
| `muted-foreground` on `background` (blockquote, meta) | 5.89:1 · Lc 70.6 | 9.71:1 · Lc −72.5 |
| `subtle-foreground` on `background` | 4.58:1 · Lc 63.7 | 7.57:1 · Lc −59.0 |
| `primary` on `background` (**links**) | 5.19:1 · **Lc 67.1** | 7.87:1 · **Lc −61.1** |
| `foreground` on `muted` (code background) | 12.41:1 · Lc 90.5 | 8.73:1 · Lc −86.8 |

All pass WCAG 2.2 AA (4.5:1, [SC 1.4.3](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum)). Under APCA's Bronze levels (body text: minimum Lc 75, preferred Lc 90; other content text: minimum Lc 60, [readtech.org](https://readtech.org/ARC/tests/bronze-simple-mode/)), light body text is between minimum and preferred, and **links fail the body minimum in both themes**: a link sits inside a paragraph, so it is body text.

### 2. Line length (measure)

- Butterick: "line length 45–90 characters or 2–3 alphabets" ([Line length](https://practicaltypography.com/line-length.html), read 2026-12-01).
- Bringhurst, quoted by webtypography.net §2.1.2: "Anything from 45 to 75 characters is widely regarded as a satisfactory length of line for a single-column page set in a serifed text face in a text size. The 66-character line … is widely regarded as ideal" ([webtypography.net 2.1.2](http://webtypography.net/2.1.2)).
- WCAG 2.2 SC 1.4.8 Visual Presentation (AAA) requires a mechanism so that "Width is no more than 80 characters or glyphs (40 if CJK)" ([Understanding 1.4.8](https://www.w3.org/WAI/WCAG22/Understanding/visual-presentation)).
- Dyson's review of screen-reading studies identifies "the number of characters per line as the critical variable in looking at line length" ([Dyson 2004, *Behaviour & IT* 23(6)](https://doi.org/10.1080/01449290410001715714), abstract via OpenAlex). The review's own numeric conclusions are behind a paywall: **unverified** beyond the abstract.
- Shipping readers measured at 1440 × 900 (script in [Verification](#verification), 2026-12-01): GitHub README 81 cpl, Anthropic news 68, Butterick's own pages 69, iA's blog 83, Wikipedia (Vector 2022) 107.

Decision: **36 em**. In Geist at 16 px it measured 64–67 median, 70–76 max characters per line across the three conversations: inside Bringhurst's 45–75, under WCAG's 80, near 66. The measure is expressed in `em` of the chat size, so it stays the same character count when the reader changes text size; it degrades only when the pane is narrower than the measure (lead page at 1280: 552 px, 64 cpl; phone: 41–43 cpl, inside Butterick's lower bound only just; nothing to gain by shrinking type there).

### 3. Size, line height, letter spacing, weight

- Butterick: "On the web, the optimal size is 15–25 pixels" ([Point size](https://practicaltypography.com/point-size.html)); line spacing "120–145% of the point size" ([Line spacing](https://practicaltypography.com/line-spacing.html)); "Lowercase letters don't ordinarily need letterspacing" ([Letterspacing](https://practicaltypography.com/letterspacing.html)).
- Rello, Pielot, Marcos, *Make It Big!* (CHI 2016, 104 participants, Wikipedia articles, Arial 10–26 pt, line spacing 0.8–1.8): "Font size had significant and large effects on readability and comprehension. Both aspects improved significantly with increasing font sizes until 18/22 points"; line spacing had "a small but significant effect on comprehension"; recommendation "18 points font size and default line spacing" ([paper PDF](https://www.pielot.org/pubs/Rello2016-Fontsize.pdf), [DOI](https://doi.org/10.1145/2858036.2858204)). Their points are on a 17-inch 1024×768 display at ~60 cm, so they do not convert one-to-one to CSS px; the direction (bigger than 14) is what carries over.
- Legge & Bigelow: fluent reading speed holds over x-heights of about 0.2° to 2° of visual angle; the critical print size "typically lies in the range from about 0.15° to 0.3°" ([J. Vision 11(5):8, 2011](https://jov.arvojournals.org/article.aspx?articleid=2191906)). At 60 cm a 16 px Geist x-height (8.5 CSS px ≈ 2.2 mm on a 96 ppi reference pixel) is ≈ 0.21°, at the low end of fluent; 14 px (7.4 px) is ≈ 0.19°, below it. **Unverified** for any given screen: CSS px to mm varies by device.
- Material 3 tokens: `body-large` 1 rem / line height 1.5 rem, `body-medium` 0.875 rem ([material-web `_md-sys-typescale.scss`](https://github.com/material-components/material-web/blob/main/tokens/versions/latest/sass/_md-sys-typescale.scss)). GitHub markdown body measured 16 px / 24 px; Tailwind Typography `prose` base is 16 px / 28 px ([styles.js](https://github.com/tailwindlabs/tailwindcss-typography/blob/main/src/styles.js)).
- Apple HIG: default text size iOS/iPadOS 17 pt (minimum 11), macOS 13 pt (minimum 10) ([Typography](https://developer.apple.com/design/human-interface-guidelines/typography)). Overlord's chat is a reading surface, not a macOS control, so the macOS 13 pt UI default does not argue for 14 px chat text.
- WCAG 1.4.8 (AAA): "Line spacing (leading) is at least space-and-a-half within paragraphs"; WCAG 1.4.12 (AA): no loss of content when line height is set to 1.5, paragraph spacing to 2×, letter spacing to 0.12×, word spacing to 0.16× the font size ([Understanding 1.4.12](https://www.w3.org/WAI/WCAG22/Understanding/text-spacing)).

Decision: **16 px chat text, line height 1.6 (25.6 px), letter spacing 0, weight 400 in both themes.** 1.6 is above WCAG's 1.5 and between GitHub (1.5) and Tailwind prose (1.75); it is above Butterick's 145%, a print-derived range, and the prototype screenshots show it does not look loose at a 66-character measure. Phones keep 16 px: Apple's iOS default is 17 pt and our measured 41–43 cpl is acceptable. Do not drop to weight 300 in dark mode: APCA's Lc 90 level is defined for "14px/weight 400 (normal)" or "18px/weight 300" ([APCA in a Nutshell](https://git.apcacontrast.com/documentation/APCA_in_a_Nutshell)), so thinner text needs larger size or more contrast, not less. The common claim that light-on-dark text should be thinner to counter halation found no acceptable source: **refused**, see [Refused](#refused).

Note on `antialiased`: `body` sets `-webkit-font-smoothing: antialiased` (`index.css`, `@apply antialiased`). MDN: switching "from subpixel rendering to anti-aliasing for light text on dark backgrounds makes it look lighter" ([font-smooth](https://developer.mozilla.org/en-US/docs/Web/CSS/font-smooth), non-standard). On current macOS there is no subpixel rendering to switch from, so this setting changes nothing there: **unverified** on other platforms; keep it.

### 4. Typeface

Measured from the fontsource 5.3.x latin woff2 files and macOS 27 system fonts with fontTools (script in [Verification](#verification)). x-height and cap height in em; "advance" is the mean lowercase advance width (a proxy for how many characters a line holds); "tnum" is the OpenType tabular-figures feature.

Table 4. Candidate faces.

| Face | x-height | Cap | Advance | tnum | Variable axes | Latin woff2 | Licence |
|---|---|---|---|---|---|---|---|
| **Geist** (today) | 0.530 | 0.710 | 0.477 | yes | wght 100–900 | 29.4 KB | OFL 1.1 ([repo](https://github.com/vercel/geist-font)) |
| Inter | 0.546 | 0.728 | 0.485 | yes | wght 100–900 (opsz in a separate file) | 48.3 KB | OFL 1.1 ([rsms.me/inter](https://rsms.me/inter/)) |
| Atkinson Hyperlegible Next | 0.496 | 0.668 | 0.449 | yes | wght 200–800 | 34.0 KB | free incl. commercial ([Braille Institute](https://www.brailleinstitute.org/freefont/)) |
| IBM Plex Sans | 0.516 | 0.698 | 0.456 | digits tabular by default | wght 100–700 | 45.7 KB | OFL 1.1 |
| Source Sans 3 | 0.478 | 0.660 | 0.406 | digits tabular by default | wght 200–900 | 28.9 KB | OFL 1.1 |
| SF Pro (system, Apple only) | 0.508 | 0.705 | 0.422 | — | — | 0 (installed) | Apple platforms only |
| Source Serif 4 | 0.475 | 0.670 | 0.490 | digits tabular by default | wght 200–900 | 50.9 KB | OFL 1.1 |
| Literata | 0.507 | 0.701 | 0.489 | yes | wght 200–900 | 52.5 KB | OFL 1.1 |
| Charter (system, macOS) | 0.481 | not set | 0.450 | digits tabular by default | — | 0 (installed) | — |
| **Geist Mono** (today) | 0.530 | 0.710 | 0.600 | — | wght 100–900 | 23.1 KB | OFL 1.1 |
| JetBrains Mono | 0.550 | 0.730 | 0.600 | — | wght 100–800 | 40.4 KB | OFL 1.1 ([README](https://github.com/JetBrains/JetBrainsMono/blob/master/README.md)) |
| SF Mono (system) | 0.526 | 0.705 | 0.618 | — | — | 0 (installed) | Apple only |

French: every fontsource face above covers `àâäçéèêëîïôöùûüœæ«»’` and their capitals in the latin subset except `Ÿ` (U+0178), which fontsource ships in the `latin-ext` subset with a `unicode-range` the browser loads only when the character appears (checked in `@fontsource-variable/geist/index.css`).

What the evidence supports:

- **No face is best for everyone.** Wallace et al. normalised size by perception and ran hundreds of crowdsourced readers: "reading speeds (WPM) increased by 35% when comparing fastest and slowest fonts without affecting reading comprehension. High WPM variability across fonts suggests that one font does not fit all" ([TOCHI 29(4), 2022](https://dl.acm.org/doi/10.1145/3502222), abstract via Semantic Scholar). That argues for a setting, not a swap.
- **Sans over serif and no italics for dyslexic readers.** Rello & Baeza-Yates, 48 readers with dyslexia, 12 fonts: "Sans serif, monospaced and roman font styles significantly improved the reading performance over serif, proportional and italic fonts" ([ASSETS 2013 PDF](https://www.changedyslexia.org/publications/pdfs/2013-ASSETS-Good%20Fonts%20for%20Dyslexia.pdf)). Keep a sans default; avoid italic for emphasis in UI chrome (markdown `*em*` stays the agent's choice).
- **Low vision**: Atkinson Hyperlegible is designed "to improve legibility and readability for individuals with low vision" (Braille Institute, maker's claim; no independent study found: **unverified**). It belongs in the setting, not as the default.
- **x-height decides apparent size.** Geist's 0.530 is larger than SF Pro (0.508), Source Sans 3 (0.478) or Charter (0.481): at the same px it reads larger. Swapping to Source Sans 3 would need ~17 px to match. CSS `font-size-adjust: ex-height from-font` exists to equalise fallbacks ([MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/font-size-adjust)); with a reading-font setting, set `font-size-adjust` so switching faces does not change the apparent size.
- **Loading cost and FOUT.** Fontsource uses `font-display: swap` by default ([docs](https://fontsource.org/docs/getting-started/display)): the fallback shows until the face loads. Geist is already in the bundle; any extra face adds 34–52 KB per style and a swap on first load. Load a setting's face only when chosen.
- **iA Writer Quattro is out**: its licence says "Do not distribute plugins, themes, or other products that imitate iA Writer" and tells others to "use IBM Plex" instead ([iA-Fonts README](https://github.com/iaolo/iA-Fonts)).
- **System stack on Apple**: `-apple-system`/`system-ui` gives SF Pro for free, but its smaller x-height and narrower advance (0.422) set ~13% more characters per line at the same px; it would only make sense with Dynamic Type (§9). Butterick's advice on system fonts is "Avoid if you can, choose wisely if you can't" ([System fonts](https://practicaltypography.com/system-fonts.html)), written for print documents.
- **Code**: Geist Mono and JetBrains Mono are metrically almost the same (advance 0.600, x-height 0.53 vs 0.55); JetBrains states its lowercase height "is maximized … it helps improve rendering in small size" (README). The difference does not pay 17 KB more and a second family; keep Geist Mono, which also pairs by design with Geist.
- **Figures**: Geist's default digits are proportional (measured: digit advances differ), with `tnum` available. Use `tabular-nums` in tables and timestamps (the app already does on times and counts).

### 5. Vertical rhythm, headings, lists, message spacing

- Butterick: space between paragraphs "Use 4–10 points" ([Space between paragraphs](https://practicaltypography.com/space-between-paragraphs.html)); headings are best emphasised "by putting space above and below … Use bold, not italic" ([Headings](https://practicaltypography.com/headings.html)).
- WCAG 1.4.8 (AAA mechanism): "paragraph spacing is at least 1.5 times larger than the line spacing"; the Understanding text explains this as a blank line between paragraphs 150% of the single-spaced blank line ([Understanding 1.4.8](https://www.w3.org/WAI/WCAG22/Understanding/visual-presentation)).
- Shipping values: GitHub 16 px paragraph margins at 16 px text (measured); Tailwind prose base 20/16 em paragraph margins, `h2` 24/16 em with 48/24 em above, `h3` 20/16 em with 32/20 em above ([styles.js](https://github.com/tailwindlabs/tailwindcss-typography/blob/main/src/styles.js)).

Today a paragraph gap is 8 px (half a line), list items 2 px apart, and a `###` heading is the body size. With 16 px body, the spec sets: paragraph and list spacing 1 em (16 px); list items 0.25 em; nested lists 0.25 em; `#`/`##` 1.25 em (20 px) semibold with 1.75 em above and 0.5 em below; `###` 1.0625 em (17 px) with 1.5 em above; `text-balance` on headings and `text-pretty` on paragraphs ([MDN text-wrap](https://developer.mozilla.org/en-US/docs/Web/CSS/text-wrap)) to avoid one-word last lines. Space above a heading is larger than below so it binds to what follows (Butterick, Headings). The 1 em paragraph gap is less than WCAG 1.4.8's AAA figure, which is a user mechanism rather than a default; comfort settings can offer it (§9).

Between turns the log gap goes from 24 px to 32 px, and rows inside an agent turn from 8 px to 12 px, so a turn reads as one block and turns separate. User vs agent stays as it is (user: tinted bubble on the right; agent: unboxed prose with an avatar), which already avoids heavy bubbles on long agent text; the user bubble now caps at the measure instead of `48rem` so a long prompt reads at the same width. On phones (< 40 rem wide) the avatar is hidden and the agent name line carries the identity, giving the text the full width.

No acceptable source gives numbers for chat-message spacing or grouping specifically; the values above are design decisions consistent with the paragraph rhythm, marked as such.

### 6. Margins, gutters, wide content, side panel

- WCAG 2.2 SC 1.4.10 Reflow: no two-dimensional scrolling at 320 CSS px, "Except for parts of the content which require two-dimensional layout"; data tables are listed among those parts ([Understanding 1.4.10](https://www.w3.org/WAI/WCAG22/Understanding/reflow)). Code blocks and tables may therefore scroll horizontally inside themselves; prose must wrap.

Spec: the log is a container (`@container`); each row is centred with `max-width: measure + gutter`. Prose, lists, headings and quotes stop at the measure. Code blocks and tables are `width: max-content; min-width: 100%; max-width: var(--wide)`, where `--wide` lets them grow to the right, up to 56 em, into the space the centred column leaves, and never past the pane. A short table stays at the measure; a wide one uses the room and then scrolls inside itself. When the brief panel opens, the pane narrows, the centring follows and the measure holds until the pane is narrower than it (lead page at 1280: 552 px column, 64 cpl, measured). The composer box is centred on the same column (measure plus gutter), so the reader's eye does not jump between the reply and the box.

### 7. Colour and contrast

- APCA Bronze: body text minimum Lc 75, preferred Lc 90; other content text minimum Lc 60 ([readtech.org Bronze](https://readtech.org/ARC/tests/bronze-simple-mode/)). APCA is not part of WCAG 2.2; WCAG 2.2's normative test stays the 4.5:1 ratio. APCA's documentation states that WCAG 2.x "overstates contrast for dark colors … As a result, WCAG 2.x contrast cannot be used for guidance designing 'dark mode'" ([APCA in a Nutshell](https://git.apcacontrast.com/documentation/APCA_in_a_Nutshell)): a claim by APCA's author, recorded as such.
- Apple HIG Dark Mode: "make sure the contrast ratio between colors is no lower than 4.5:1. For custom foreground and background colors, strive for a contrast ratio of 7:1, especially in small text" ([Dark Mode](https://developer.apple.com/design/human-interface-guidelines/dark-mode)).
- Material Design 2 dark theme: recommended surface `#121212` rather than black, because "light text on a dark grey surface has less contrast than light text on a black surface" ([m2.material.io dark theme](https://m2.material.io/design/color/dark-theme.html)). Overlord's dark background `rgb(31 35 43)` is already a dark grey; no change.
- Polarity: dark text on light background gave better acuity and proofreading for both younger and older adults (Piepenbrock et al., *Ergonomics* 56(7), 2013, [PubMed 23654206](https://pubmed.ncbi.nlm.nih.gov/23654206/)). Apple asks apps to follow the system appearance rather than offer their own ([Dark Mode](https://developer.apple.com/design/human-interface-guidelines/dark-mode)). Keep `system` as the default theme.

Table 5. Spec colours, computed (same script). "Reading" is the new chat surface.

| Pair | Light | Dark |
|---|---|---|
| `foreground` on `reading` | 13.84:1 · **Lc 97.8** (was 86.4) | 13.66:1 · Lc −94.7 (unchanged surface) |
| `reading-link` on `reading` | `rgb(52 74 102)` 8.60:1 · **Lc 87.1** (was 67.1) | `rgb(180 220 232)` 10.76:1 · **Lc −78.7** (was −61.1) |
| `muted-foreground` on `reading` (quotes) | 7.00:1 · Lc 82.0 | 9.71:1 · Lc −72.5 |
| `foreground` on `reading-code` | `rgb(236 239 244)`: 12.65:1 · Lc 91.7 | `rgb(43 48 59)`: 11.47:1 · Lc −92.1 |

The light reading surface `#F8F9FB` is nearly white with the palette's blue cast; the app's chrome keeps `--background` so the chat pane reads as the page's paper. Links keep an underline (0.06 em, offset 0.2 em) so they do not rely on colour alone. Dark muted text (Lc −72.5) is used only for quotes and meta; it is under the Lc 75 body minimum, so do not use `muted-foreground` for prose.

### 8. Long replies, code, tables, tool calls

What exists today (read in source): consecutive tool calls fold into one "Worked for … N tool calls" group (`Group.tsx`), collapsed unless Details is on; thinking folds (`Thinking.tsx`); the log follows the bottom only while the reader is at the bottom and shows a "Jump to the latest message" button otherwise (`Transcript.tsx:125-189`), honouring `prefers-reduced-motion`. Browsers keep the reading position when content above changes through scroll anchoring, on by default ([MDN overflow-anchor](https://developer.mozilla.org/en-US/docs/Web/CSS/overflow-anchor)).

Spec additions, by evidence strength:

- **Code blocks**: 0.875 em (14 px) / 1.6, `px-4 py-3`, 8 px radius, a faint border; no wrapping (scroll inside, allowed by 1.4.10); inline code 0.875 em on the code surface. Add a copy button on hover/focus and always on touch, at least 24 × 24 px ([SC 2.5.8](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum)); 44 px on touch as the app already does. No line numbers: chat snippets are short and numbers break copy-paste. (Copy button not in the prototype.)
- **Tables**: 0.9375 em (15 px) / 1.5, `tabular-nums`, cells `px-3 py-1.5`, top-aligned, header rule stronger than row rules.
- **Long reply navigation**: when an agent reply is taller than the viewport, a "Back to the start of this reply" affordance at the jump button's place. No primary source found on scroll aids in chat UIs: a design proposal, **unverified** by any study.
- **Tool rows**: keep 12 px (`text-xs`) monospace: they are scanned, not read, and APCA's Lc 60 non-body level covers them. Raise them only with the size setting.

### 9. Comfort settings and OS settings

- Apple HIG Accessibility: "give people the option to enlarge text by at least 200 percent … either through custom UI, or by adopting Dynamic Type" ([Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility)). WCAG 1.4.4: text resizable "up to 200 percent without loss of content or functionality" ([Understanding 1.4.4](https://www.w3.org/WAI/WCAG22/Understanding/resize-text)).
- WebKit exposes Dynamic Type to the web only through `font: -apple-system-body` and related keywords ([WebKit blog](https://webkit.org/blog/3709/using-the-system-font-in-web-content/)); a `rem` size alone does not follow iOS's text-size setting. Adopting it in the PWA on iOS would set the root size from the system and let every `rem` follow: **unverified** in our PWA (no device test run).

Spec: a Settings → Reading group with **Text size** S/M/L/XL = 15/16/18/20 px (`--chat-size` 0.9375/1/1.125/1.25 rem), **Width** narrow/normal/wide = 32/36/44 em (`--measure`), **Font** Geist / Atkinson Hyperlegible Next / Literata (serif), **Spacing** normal / relaxed (line height 1.6 → 1.8, paragraph gap 1 em → 2 em, the values WCAG 1.4.12 tests; a step toward 1.4.8's AAA mechanism). All are CSS custom properties on `:root`, stored with the other web settings. Everything is in `rem`/`em`, so the browser's default text size and page zoom keep working. Motion is already handled by the global `prefers-reduced-motion` block in `index.css`.

### 10. Accessibility checks of the prototype

- Reflow at 320 × 640: no horizontal page scroll, no horizontal log scroll, no clipped prose; median 31–34 cpl (measured).
- WCAG 1.4.12 override (line height 1.5, paragraph spacing 2 em, letter spacing 0.12 em, word spacing 0.16 em, injected as `!important`) at 320 px: no horizontal scroll, no clipped text (measured; only `sr-only` labels report overflow, by design).
- 200% zoom on a 1440 × 900 window, simulated as a 720 × 450 CSS px viewport at device scale 4: the measure stays 576 px, 64–67 cpl, no horizontal scroll (measured).

---

## Ranked changes

Impact is a judgement from the measurements above; effort is lines changed in the prototype or an estimate where not prototyped.

| # | Change | Impact | Effort | Files |
|---|---|---|---|---|
| 1 | Reading column: 36 em measure, centred, avatar gutter; wide code/tables to 56 em | High: 111–144 → 64–67 cpl on agent pages | S (prototyped, ~10 lines) | `Transcript.tsx`, `Markdown.tsx`, `Composer.tsx`, `index.css` |
| 2 | Chat text 16/1.6; code 14/1.6; tables 15/1.5; inline code 0.875 em | High: +14% size on every line, +17% code | S (prototyped) | `Message.tsx`, `Markdown.tsx`, `Composer.tsx` |
| 3 | Rhythm: 1 em paragraphs/lists, bigger headings, 32 px between turns | Medium: scannability of long replies | S (prototyped) | `Markdown.tsx`, `Transcript.tsx` |
| 4 | Reading surface and link token (APCA Lc 87 / −79) | Medium: links pass the body minimum | S (prototyped) | `index.css`, `Markdown.tsx` |
| 5 | Copy button on code blocks | Medium | S | `Markdown.tsx` |
| 6 | Comfort settings: size, width, spacing | Medium (high for low-vision readers) | M | settings route, `index.css` |
| 7 | Reading-font setting with lazy-loaded faces and `font-size-adjust` | Medium for some readers (Wallace 2022) | M | settings, `main.tsx` font imports |
| 8 | Back-to-start-of-reply control | Low–medium, unproven | M | `Transcript.tsx` |
| 9 | iOS Dynamic Type via `-apple-system-body` in the PWA | Medium on iPhone, unverified | S to try, needs a device | `index.css` |

---

## Spec

Ready for an implementation ticket. Values are what the prototype renders except where marked *(not prototyped)*.

### Tokens (`web/src/index.css`)

```css
@theme inline {
  --text-chat: var(--chat-size);
  --color-reading: var(--reading);
  --color-reading-code: var(--reading-code);
  --color-reading-link: var(--reading-link);
}
:root {
  --chat-size: 1rem;            /* S 0.9375 · M 1 · L 1.125 · XL 1.25 (setting) */
  --chat-leading: 1.6;          /* relaxed: 1.8, with paragraph gap 2em (setting) */
  --measure: calc(var(--chat-size) * 36);       /* narrow ×32 · wide ×44 (setting) */
  --measure-wide: calc(var(--chat-size) * 56);
  --gutter: 2.5rem;             /* avatar column; 0 under 40rem */
  --wide: min(var(--measure-wide),
              calc(min(100cqi, (100cqi + var(--measure) + var(--gutter)) / 2) - var(--gutter)));
  --reading: rgb(248 249 251);
  --reading-code: rgb(236 239 244);
  --reading-link: rgb(52 74 102);
}
.dark {
  --reading: rgb(31 35 43);
  --reading-code: rgb(43 48 59);
  --reading-link: rgb(180 220 232);
}
@media (width < 40rem) { :root { --gutter: 0rem; } }
```

Font stacks: unchanged (`"Geist Variable", ui-sans-serif, system-ui, sans-serif`; `"Geist Mono Variable", ui-monospace, "SF Mono", Menlo, monospace`). Setting faces *(not prototyped)*: `"Atkinson Hyperlegible Next Variable", …` and `"Literata Variable", Charter, Georgia, serif`, each imported only when chosen, with `font-size-adjust: ex-height 0.53` so they match Geist's apparent size.

### Per element (all sizes in `em` of `--chat-size` unless px)

| Element | Size / line height | Spacing | Width | Other |
|---|---|---|---|---|
| Log | — | gap 32 px between turns; `py-6`; `sm:px-6` | rows `max-width: measure + gutter`, centred | `@container`; pane background `--reading` |
| Agent turn | — | gap 12 px between rows | — | avatar hidden under 40 rem |
| Agent prose `p` | 1 em / 1.6 | `my-[1em]`, first/last 0 | `max-width: measure` | `text-pretty` |
| User bubble | 1 em / 1.6 | `px-4 py-2.5` | `max-width: min(85%, measure)` | tinted, unchanged |
| `ul`/`ol` | inherit | `my-[1em]`; nested `my-[0.25em]`; `pl-[1.5em]` | measure | markers `muted-foreground` |
| `li` | inherit | `my-[0.25em]`; `li > p` 0.5 em | — | — |
| `#`/`##` | 1.25 em / 1.3, 600 | 1.75 em above, 0.5 em below | measure | `text-balance` |
| `###` | 1.0625 em / 1.4, 600 | 1.5 em above, 0.25 em below | measure | `text-balance` |
| Blockquote | inherit | `my-[1em]`, `pl-[1em]` | measure | 3 px `border-strong` rule, `muted-foreground` |
| Inline code | 0.875 em | `px-[0.3em] py-[0.1em]` | — | `--reading-code`, radius 0.25 em |
| Code block | 0.875 em / 1.6 | `my-[1em]`, `px-4 py-3` | `w-max min-w-full max-w-(--wide)` | scrolls in x; faint border; radius 8 px; copy button *(not prototyped)* |
| Table | 0.9375 em / 1.5 | `my-[1em]`; cells `px-3 py-1.5` | `w-max min-w-full max-w-(--wide)` | `tabular-nums`; `th` bottom rule `border-strong`, `td` `border-faint`; `align-top` |
| Link | inherit | — | — | `--reading-link`, underline 0.06 em, offset 0.2 em |
| `hr` | — | `my-[1.5em]` | measure | — |
| Tool row, thinking | 12 px (unchanged) | — | — | scales with the size setting *(not prototyped)* |
| Composer | 1 em / 1.6 (≥ 16 px keeps iOS from zooming) | — | `max-width: measure + gutter + 3rem`, centred | — |

### Breakpoints

| Width | Measure | Gutter | Expected cpl (Geist, 16 px) |
|---|---|---|---|
| < 40 rem (phone) | pane − 2 × 16 px | 0 | 41–43 at 390, 31–34 at 320 (measured) |
| ≥ 40 rem, pane < measure + gutter | pane − 2 × 24 px − gutter | 2.5 rem | 64 at 1280 with brief open (measured) |
| pane ≥ measure + gutter | 36 em | 2.5 rem | 64–67 median, ≤ 76 max (measured) |

Code and tables widen to at most 56 em, and never past the pane.

### Acceptance checks for the implementation ticket

- `readability` scenario at 1280/1440/1920: prose median 60–70 cpl, max ≤ 80.
- 320 px and the 1.4.12 override: no horizontal page scroll; prose not clipped.
- APCA: prose ≥ Lc 90 light, ≥ |Lc 90| dark; links ≥ Lc 75 both themes; WCAG 2.2 ≥ 4.5:1 for every text pair.
- Existing Storybook stories for `Message`, `Markdown`, `ToolCall`, `Group` updated to the new sizes.

---

## Verification

What was run (2026-12-01, macOS 27.2, Chromium via Playwright 1.65.1):

- `bun e2e/fake/readability-shots.ts /tmp/readability before|after` on the prototype branch: starts `just web-fake readability`, screenshots every conversation at 1280/1440/1920/390 in both themes and writes computed styles and cpl; `ONLY=reflow-320,zoom200-1440` and `SPACING=1` run the reflow, zoom and text-spacing checks. Results in Tables 1–2 and §10.
- Contrast: WCAG 2.x relative luminance and APCA-W3 0.0.98G-4g implemented in Python; check value `#888`/`#fff` = Lc 63.06.
- Fonts: `uv run --with fonttools --with brotli` over fontsource 5.3.x `*-latin-wght-normal.woff2` and `/System/Library/Fonts` (x-height from `OS/2.sxHeight`, or the bounds of `x` when absent; advances from `hmtx`; features from `GSUB`).
- Shipping readers: a Playwright script reading computed styles on GitHub, Wikipedia, practicaltypography.com, ia.net and anthropic.com at 1440 × 900. Medium blocked the headless browser (no result).

Not run: any iOS device (Dynamic Type), any screen-reader pass, any reader study of our own.

---

## Refused

- **"Use a lighter weight for light text on dark backgrounds (halation)."** Searched WCAG 2.2 Understanding 1.4.3, Apple HIG Dark Mode, Material dark theme and APCA docs. None gives a weight change for dark mode; APCA ties weight to size and contrast in both polarities. Only design blogs make the claim. Where to look next: APCA's Silver/Gold lookup tables, or a polarity × weight study.
- **How Claude.ai, ChatGPT, Linear and Slack set their chat text.** Their chat surfaces need a signed-in session; no public documentation states their values, and screenshots in blog posts are not a source. Not measured. Anthropic's public news page (anthropicSerif, 16.7 px / 1.53, 68 cpl) is a marketing page, not the chat, and is listed only as a shipping reader.
- **Dyson & Haselgrove 2001's numeric result** (often quoted as "55 characters per line best for comprehension"). The paper ([DOI](https://doi.org/10.1006/ijhc.2001.0458)) is paywalled; the author's open copy returned 404, and no abstract was available through Semantic Scholar or OpenAlex. Not cited for any number.
- **Spacing between chat messages, grouping of turns.** No primary source gives numbers for conversational UIs; the spec's values are design choices tied to the paragraph rhythm.

## Assumptions

- **Desktop reading distance ~60 cm, phone ~35 cm.** Used only to sanity-check visual angle (§3); a closer or farther reader shifts the ideal size, which the size setting covers.
- **Geist stays the brand face.** The question allowed a swap; no measured advantage justified it (§4). The alternative, a global switch to Inter or Atkinson, is ruled out as default and kept as a setting.
- **APCA as a design target, WCAG 2.2 AA as the compliance floor.** APCA is not normative; every spec pair also passes 4.5:1.
- **Scope is the chat surfaces.** The new tokens are introduced for the chat pane only; the rest of the app keeps its 14 px UI scale.
- **Mockups are 3 conversations from the user's own sessions** (an overlord design answer, a Mimic source audit in French, a PR review); the repository is private.

---

## Sources

### Used

| Source | Version / date | Supports |
|---|---|---|
| [Butterick, *Line length*](https://practicaltypography.com/line-length.html) | read 2026-12-01 | 45–90 cpl |
| [Butterick, *Point size*](https://practicaltypography.com/point-size.html) | read 2026-12-01 | 15–25 px on the web |
| [Butterick, *Line spacing*](https://practicaltypography.com/line-spacing.html) | read 2026-12-01 | 120–145% |
| [Butterick, *Space between paragraphs*](https://practicaltypography.com/space-between-paragraphs.html) | read 2026-12-01 | 4–10 pt |
| [Butterick, *Letterspacing*](https://practicaltypography.com/letterspacing.html) | read 2026-12-01 | no tracking on lowercase |
| [Butterick, *Headings*](https://practicaltypography.com/headings.html) | read 2026-12-01 | space above/below, bold |
| [Butterick, *System fonts*](https://practicaltypography.com/system-fonts.html) | read 2026-12-01 | system font caution |
| [Bringhurst via webtypography.net §2.1.2](http://webtypography.net/2.1.2) | quotes *Elements of Typographic Style* | 45–75, 66 ideal |
| [WCAG 2.2 Understanding 1.4.8](https://www.w3.org/WAI/WCAG22/Understanding/visual-presentation) | W3C, WCAG 2.2 | ≤ 80 chars, 1.5 leading, paragraph spacing |
| [WCAG 2.2 Understanding 1.4.12](https://www.w3.org/WAI/WCAG22/Understanding/text-spacing) | W3C | text-spacing override values |
| [WCAG 2.2 Understanding 1.4.10](https://www.w3.org/WAI/WCAG22/Understanding/reflow) | W3C | 320 px reflow, tables exempt |
| [WCAG 2.2 Understanding 1.4.3](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum) | W3C | 4.5:1 |
| [WCAG 2.2 Understanding 1.4.4](https://www.w3.org/WAI/WCAG22/Understanding/resize-text) | W3C | 200% resize |
| [WCAG 2.2 Understanding 2.5.8](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum) | W3C | 24 × 24 px targets |
| [APCA in a Nutshell](https://git.apcacontrast.com/documentation/APCA_in_a_Nutshell) | Myndex, read 2026-12-01 | Lc levels, weight/size, dark-mode claim |
| [APCA Bronze Simple Mode](https://readtech.org/ARC/tests/bronze-simple-mode/) | readtech.org, read 2026-12-01 | Lc 75/90 body, 60 other |
| [Apple HIG Typography](https://developer.apple.com/design/human-interface-guidelines/typography) | read 2026-12-01 | 17 pt iOS, 13 pt macOS defaults |
| [Apple HIG Dark Mode](https://developer.apple.com/design/human-interface-guidelines/dark-mode) | read 2026-12-01 | 4.5:1 min, 7:1 for small text, follow system |
| [Apple HIG Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility) | read 2026-12-01 | 200% text, Dynamic Type |
| [Material 3 typescale tokens](https://github.com/material-components/material-web/blob/main/tokens/versions/latest/sass/_md-sys-typescale.scss) | material-web `main`, 2026-12-01 | body-large 16/24 |
| [Material 2 dark theme](https://m2.material.io/design/color/dark-theme.html) | Material Design 2 | dark grey over black |
| [Tailwind Typography styles.js](https://github.com/tailwindlabs/tailwindcss-typography/blob/main/src/styles.js) | `main`, 2026-12-01 | prose spacing values |
| [Rello, Pielot, Marcos 2016](https://www.pielot.org/pubs/Rello2016-Fontsize.pdf) | CHI 2016, DOI 10.1145/2858036.2858204 | bigger text reads better, to 18 pt |
| [Rello & Baeza-Yates 2013](https://www.changedyslexia.org/publications/pdfs/2013-ASSETS-Good%20Fonts%20for%20Dyslexia.pdf) | ASSETS 2013 | sans, roman over serif, italic |
| [Wallace et al. 2022](https://dl.acm.org/doi/10.1145/3502222) | TOCHI 29(4); abstract via Semantic Scholar | 35% font effect, no single best |
| [Legge & Bigelow 2011](https://jov.arvojournals.org/article.aspx?articleid=2191906) | J. Vision 11(5):8 | fluent x-height range, critical print size |
| [Dyson 2004](https://doi.org/10.1080/01449290410001715714) | Behaviour & IT 23(6); abstract via OpenAlex | cpl is the variable that matters |
| [Piepenbrock et al. 2013](https://pubmed.ncbi.nlm.nih.gov/23654206/) | Ergonomics 56(7) | positive polarity advantage |
| [MDN font-size-adjust](https://developer.mozilla.org/en-US/docs/Web/CSS/font-size-adjust), [font-optical-sizing](https://developer.mozilla.org/en-US/docs/Web/CSS/font-optical-sizing), [text-wrap](https://developer.mozilla.org/en-US/docs/Web/CSS/text-wrap), [overflow-anchor](https://developer.mozilla.org/en-US/docs/Web/CSS/overflow-anchor), [font-smooth](https://developer.mozilla.org/en-US/docs/Web/CSS/font-smooth) | read 2026-12-01 | CSS behaviour |
| [WebKit, system font in web content](https://webkit.org/blog/3709/using-the-system-font-in-web-content/) | WebKit blog | `-apple-system-body`, Dynamic Type |
| [Fontsource font display](https://fontsource.org/docs/getting-started/display) | read 2026-12-01 | `swap` default |
| [vercel/geist-font](https://github.com/vercel/geist-font), [Inter](https://rsms.me/inter/), [JetBrains Mono README](https://github.com/JetBrains/JetBrainsMono/blob/master/README.md), [Braille Institute](https://www.brailleinstitute.org/freefont/), [iA-Fonts](https://github.com/iaolo/iA-Fonts) | read 2026-12-01 | licences, design intent |
| Fontsource packages `@fontsource-variable/*` | 5.3.0 / 5.3.1 (npm) | measured metrics, sizes (Table 4) |
| Overlord `web/` source | `main` 4d4e7e6d | Tables 1, 3 |

### Rejected

| Lead | Why |
|---|---|
| Mackenzie Bowes, *Setting body text for the screen*; evanwill "Estimating ideal text body width"; branchfromhead Butterick summary | blogs; the primary sources they cite are used directly |
| NN/g, *Dark mode vs. light mode* | secondary summary of the polarity studies; Piepenbrock 2013 cited directly |
| Material 3 site (m3.material.io) | client-rendered, no readable text; token file used instead |
| Primer typography docs | page did not expose numbers; GitHub measured in the browser instead |
| Dyson & Haselgrove 2001 | no accessible text (see Refused) |
| British Dyslexia Association style guide | page did not load (237 bytes); not cited |
| Blog posts and share-link pages about ChatGPT/Claude UIs | not primary; no values |
| Medium article (measurement) | headless browser blocked |
