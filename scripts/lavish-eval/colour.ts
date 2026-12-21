/** The colour rule: no hex, `rgb()`, `hsl()` or named colour in a style, an SVG paint or a Tailwind utility. */

import { classTokens, cssTexts, declarations, type Scan } from "./scan.ts";
import type { Finding } from "./types.ts";

/** CSS's named colours; `transparent`, `currentcolor` and the global keywords are not colours of a palette. */
const NAMED_COLOURS = new Set(
  `aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood
  cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray
  darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen
  darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue
  firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew
  hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan
  lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray
  lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue
  mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred
  midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid
  palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple
  rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue
  slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white
  whitesmoke yellow yellowgreen`.split(/\s+/u),
);

const COLOUR_PROPERTIES = new Set([
  "accent-color",
  "background",
  "background-color",
  "background-image",
  "border",
  "border-block",
  "border-block-color",
  "border-bottom",
  "border-bottom-color",
  "border-color",
  "border-inline",
  "border-inline-color",
  "border-left",
  "border-left-color",
  "border-right",
  "border-right-color",
  "border-top",
  "border-top-color",
  "box-shadow",
  "caret-color",
  "color",
  "column-rule",
  "column-rule-color",
  "fill",
  "flood-color",
  "lighting-color",
  "outline",
  "outline-color",
  "scrollbar-color",
  "stop-color",
  "stroke",
  "text-decoration",
  "text-decoration-color",
  "text-emphasis-color",
  "text-shadow",
]);
/** Attributes that carry a colour: SVG's presentation attributes and the legacy `bgcolor`. */
const COLOUR_ATTRIBUTES = new Set([...COLOUR_PROPERTIES, "bgcolor"]);

const VAR_HEAD = /var\(\s*--[\w-]+\s*,?/giu;
const URL_OR_STRING = /url\([^)]*\)|"[^"]*"|'[^']*'/giu;
const HEX = /#[0-9a-f]{3,8}\b/iu;
const COLOUR_FUNCTION = /\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/iu;
const WORD = /[a-z]+/giu;
const ARBITRARY_COLOUR = /\[(?:#[0-9a-f]{3,8}|(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\()/iu;
/** An arbitrary value that is a bare word (`bg-[red]`, `text-[color:tomato]`): a colour when the word is a named one. */
const ARBITRARY_WORD = /-\[(?:color:)?(?<word>[a-z]+)\]$/iu;
/** Tailwind's palette and `black`/`white`, as a colour utility with any variants and opacity. */
const PALETTE_UTILITY =
  /^(?:[^:\s]+:)*(?:bg|text|border|border-[xytblrse]|ring|outline|divide|fill|stroke|accent|caret|decoration|shadow|placeholder|from|via|to)-(?:(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}|white|black)(?:\/(?:\d+|\[[^\]]+\]))?$/u;

/** The colour literals a CSS value holds: a hex, a colour function, a named colour. `var(--x)` and `url()` hold none. */
export function colourLiterals(value: string): string[] {
  const bare = value.replace(URL_OR_STRING, " ").replace(VAR_HEAD, " ");
  const out = [HEX.exec(bare)?.[0], COLOUR_FUNCTION.exec(bare)?.[0]].filter(
    (literal): literal is string => literal !== undefined,
  );
  for (const [word] of bare.toLowerCase().matchAll(WORD)) {
    if (NAMED_COLOURS.has(word)) {
      out.push(word);
    }
  }
  return out;
}

function literalFindings(where: string, value: string): Finding[] {
  return colourLiterals(value).map((literal) => ({
    detail: `${literal} in ${where}`,
    rule: "colour",
  }));
}

export function colourFindings(page: Scan): Finding[] {
  const found: Finding[] = [];
  for (const css of cssTexts(page)) {
    for (const { property, value } of declarations(css)) {
      if (COLOUR_PROPERTIES.has(property) || property.startsWith("--")) {
        found.push(...literalFindings(`${property}: ${value.trim()}`, value));
      }
    }
  }
  for (const { name, value } of page.attributes) {
    if (COLOUR_ATTRIBUTES.has(name)) {
      found.push(...literalFindings(`${name}="${value}"`, value));
    }
  }
  for (const token of classTokens(page)) {
    const word = ARBITRARY_WORD.exec(token)?.groups?.["word"]?.toLowerCase();
    if (
      ARBITRARY_COLOUR.test(token) ||
      PALETTE_UTILITY.test(token) ||
      (word !== undefined && NAMED_COLOURS.has(word))
    ) {
      found.push({ detail: `class ${token}`, rule: "colour" });
    }
  }
  return found;
}
