import { Radio } from "@base-ui/react/radio";
import { RadioGroup } from "@base-ui/react/radio-group";
import { DEFAULT_READING, type Reading } from "@overlord/core/reading/reading";
import { RotateCcwIcon } from "lucide-react";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Markdown, NoImage } from "@/components/organisms/Markdown";
import { resetReading, setReading, useReading } from "./reading";

type Option<V extends string> = {
  readonly value: V;
  /** What the segment shows. */
  readonly label: string;
  /** What a screen reader hears, starting with the label. */
  readonly spoken: string;
};

const SIZE_OPTIONS: readonly Option<Reading["size"]>[] = [
  { label: "XS", spoken: "XS, 14 pixels", value: "xs" },
  { label: "S", spoken: "S, 15 pixels", value: "s" },
  { label: "M", spoken: "M, 16 pixels", value: "m" },
  { label: "L", spoken: "L, 18 pixels", value: "l" },
  { label: "XL", spoken: "XL, 20 pixels", value: "xl" },
];
/** Spoken as the size body text draws at: 13px design × 1.15 × the step's `UI_TEXT_SCALES`, rounded. */
const UI_SIZE_OPTIONS: readonly Option<Reading["ui"]>[] = [
  { label: "XS", spoken: "XS, body text 13 pixels", value: "xs" },
  { label: "S", spoken: "S, body text 14 pixels", value: "s" },
  { label: "M", spoken: "M, body text 15 pixels", value: "m" },
  { label: "L", spoken: "L, body text 17 pixels", value: "l" },
  { label: "XL", spoken: "XL, body text 19 pixels", value: "xl" },
];
const SUGGEST_OPTIONS: readonly Option<Reading["suggest"]>[] = [
  { label: "On", spoken: "On, the empty box proposes the next message", value: "on" },
  {
    label: "Off",
    spoken: "Off, the box proposes nothing and no proposal is requested",
    value: "off",
  },
];
const WIDTH_OPTIONS: readonly Option<Reading["width"]>[] = [
  { label: "Narrow", spoken: "Narrow, about 58 characters a line", value: "narrow" },
  { label: "Normal", spoken: "Normal, about 66 characters a line", value: "normal" },
  { label: "Wide", spoken: "Wide, about 80 characters a line", value: "wide" },
  {
    label: "Fluid",
    spoken:
      "Fluid, the text and the message box fill the page beside the navigator and the right pane",
    value: "fluid",
  },
];
const SPACING_OPTIONS: readonly Option<Reading["spacing"]>[] = [
  {
    label: "Tight",
    spoken: "Tight, shorter lines and no blank line between paragraphs",
    value: "tight",
  },
  { label: "Normal", spoken: "Normal", value: "normal" },
  {
    label: "Relaxed",
    spoken: "Relaxed, taller lines and a blank line between paragraphs",
    value: "relaxed",
  },
];
const FONT_OPTIONS: readonly Option<Reading["font"]>[] = [
  {
    label: "Mono",
    spoken: "JetBrains Mono, a monospaced face with ligatures, like a terminal",
    value: "mono",
  },
  { label: "Geist", spoken: "Geist, the app's face", value: "geist" },
  { label: "Atkinson", spoken: "Atkinson Hyperlegible, drawn for low vision", value: "atkinson" },
  { label: "Literata", spoken: "Literata, a serif for long reading", value: "literata" },
];
const NAVIGATOR_OPTIONS: readonly Option<Reading["navigator"]>[] = [
  { label: "Off", spoken: "Off", value: "off" },
  {
    label: "Contents",
    spoken: "Contents, a short title for each of your messages and the moments that matter",
    value: "contents",
  },
  {
    label: "Minimap",
    spoken: "Minimap, the whole conversation in miniature, coloured by kind",
    value: "minimap",
  },
];

const MINIMAP_LOOK_OPTIONS: readonly Option<Reading["minimapLook"]>[] = [
  { label: "Code", spoken: "Code, lines of text like VS Code's minimap", value: "code" },
  { label: "Blocks", spoken: "Blocks, one soft block per message", value: "blocks" },
];

const CODE_OPTIONS: readonly Option<Reading["code"]>[] = [
  {
    label: "Scroll",
    spoken: "Scroll, a long line scrolls sideways inside its block",
    value: "scroll",
  },
  { label: "Wrap", spoken: "Wrap, a long line continues on the next line", value: "wrap" },
];

const SAMPLE = `A reply reads at this size, width and spacing: the [measure](https://practicaltypography.com/line-length.html) stays near 66 characters a line whatever the size, and \`inline code\` keeps its place in the sentence.

\`\`\`sh
launchctl kickstart -k gui/$(id -u)/io.spare-cycles.overlord.core && sleep 3 && launchctl print gui/$(id -u)/io.spare-cycles.overlord.core | grep state
\`\`\`

Le texte français garde ses accents, ses « guillemets » et son œuvre.`;

/** One choice among a few, as a row of segments: a radio group, so the arrow keys move between them. */
function Segments<V extends string>({
  label,
  hint,
  options,
  value,
  onChange,
}: {
  readonly label: string;
  readonly hint: string;
  readonly options: readonly Option<V>[];
  readonly value: V;
  readonly onChange: (value: V) => void;
}) {
  const id = useId();
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2">
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="font-medium text-sm" id={`${id}-label`}>
          {label}
        </span>
        <p
          className="max-w-measure-hint text-pretty text-muted-foreground text-xs"
          id={`${id}-hint`}
        >
          {hint}
        </p>
      </div>
      <RadioGroup
        aria-describedby={`${id}-hint`}
        aria-labelledby={`${id}-label`}
        className="flex shrink-0 rounded-lg border border-input bg-card p-0.5"
        onValueChange={(next) => {
          const picked = options.find((o) => o.value === next);
          if (picked !== undefined) {
            onChange(picked.value);
          }
        }}
        value={value}
      >
        {options.map((o) => (
          <Radio.Root
            aria-label={o.spoken}
            className="flex h-7 min-w-9 items-center justify-center rounded-md px-2.5 text-muted-foreground text-sm outline-none transition-colors hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring data-checked:bg-accent data-checked:font-medium data-checked:text-accent-foreground pointer-coarse:h-10"
            key={o.value}
            value={o.value}
          >
            {o.label}
          </Radio.Root>
        ))}
      </RadioGroup>
    </div>
  );
}

/**
 * Settings → Reading: how this browser sets the chat's text and the interface's. Each choice applies at once, to every
 * open chat and tab, and the sample under them shows it. Sizes follow the browser's text size and zoom too, and on an
 * iPhone its text size setting.
 */
export function ReadingSection() {
  const reading = useReading();
  const changed = (Object.keys(DEFAULT_READING) as (keyof Reading)[]).some(
    (k) => reading[k] !== DEFAULT_READING[k],
  );
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col divide-y">
        <Segments
          hint="The chat's text and the message box's; tool rows and names follow it."
          label="Chat text size"
          onChange={(size) => setReading({ size })}
          options={SIZE_OPTIONS}
          value={reading.size}
        />
        <Segments
          hint="Everything outside the chat's text: navigation, cards, settings, the dashboard. The chat keeps its own size."
          label="Interface text size"
          onChange={(ui) => setReading({ ui })}
          options={UI_SIZE_OPTIONS}
          value={reading.ui}
        />
        <Segments
          hint="After a turn, the model proposes your next message in grey in the empty box: Tab or → inserts it, Esc or typing dismisses it. Each proposal costs one extra model request."
          label="Next message"
          onChange={(suggest) => setReading({ suggest })}
          options={SUGGEST_OPTIONS}
          value={reading.suggest}
        />
        <Segments
          hint="How long a line of a reply runs; Fluid fills the page beside the navigator and the right pane, the message box too. Tables may be wider."
          label="Width"
          onChange={(width) => setReading({ width })}
          options={WIDTH_OPTIONS}
          value={reading.width}
        />
        <Segments
          hint="Tight sets shorter lines and no blank line between paragraphs; Relaxed sets taller lines and a blank line between them."
          label="Spacing"
          onChange={(spacing) => setReading({ spacing })}
          options={SPACING_OPTIONS}
          value={reading.spacing}
        />
        <Segments
          hint="The face replies are set in. Mono (JetBrains Mono, with ligatures) is built in; the others are fetched the first time you choose one."
          label="Font"
          onChange={(font) => setReading({ font })}
          options={FONT_OPTIONS}
          value={reading.font}
        />
        <Segments
          hint="A line of code longer than the column scrolls inside its block, or wraps onto the next line."
          label="Code blocks"
          onChange={(code) => setReading({ code })}
          options={CODE_OPTIONS}
          value={reading.code}
        />
        <Segments
          hint="Beside the conversation on a wide screen, from a button on a phone: your questions, the agent's asks, decisions, problems and what got done, each in its colour."
          label="Navigator"
          onChange={(navigator) => setReading({ navigator })}
          options={NAVIGATOR_OPTIONS}
          value={reading.navigator}
        />
        {reading.navigator === "minimap" ? (
          <Segments
            hint="Code draws each message as lines of text, as VS Code does; Blocks draws one soft block per message."
            label="Minimap style"
            onChange={(minimapLook) => setReading({ minimapLook })}
            options={MINIMAP_LOOK_OPTIONS}
            value={reading.minimapLook}
          />
        ) : null}
      </div>
      <figure className="flex flex-col gap-1.5">
        <figcaption className="text-muted-foreground text-xs">Sample</figcaption>
        <div className="reading chat-face rounded-xl border bg-reading px-4 py-3 text-(length:--chat-text) leading-(--chat-leading)">
          <Markdown image={NoImage} text={SAMPLE} />
        </div>
      </figure>
      <p className="text-muted-foreground text-xs">
        Kept in this browser. Your browser's text size and zoom, and an iPhone's text size, scale it
        too.
      </p>
      <div>
        <Button disabled={!changed} onClick={resetReading} size="dense" variant="outline">
          <RotateCcwIcon data-icon="inline-start" />
          Reset to the defaults
        </Button>
      </div>
    </div>
  );
}
