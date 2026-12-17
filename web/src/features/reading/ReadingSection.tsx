import { Radio } from "@base-ui/react/radio";
import { RadioGroup } from "@base-ui/react/radio-group";
import { DEFAULT_READING, type Reading } from "@overlord/core/reading/reading";
import { RotateCcwIcon } from "lucide-react";
import { useId } from "react";
import { Markdown, NoImage } from "@/components/Markdown";
import { Button } from "@/components/ui/button";
import { readingSectionText } from "./ReadingSection.i18n";
import { resetReading, setReading, useReading } from "./reading";

type Option<V extends string> = {
  readonly value: V;
  /** What the segment shows. */
  readonly label: string;
  /** What a screen reader hears, starting with the label. */
  readonly spoken: string;
};

type Text = Parameters<typeof readingSectionText>[0];

function option<V extends string>(value: V, label: Text, spoken: Text = label): Option<V> {
  return { label: readingSectionText(label), spoken: readingSectionText(spoken), value };
}

const SIZES = [
  ["xs", "sizeXs"],
  ["s", "sizeS"],
  ["m", "sizeM"],
  ["l", "sizeL"],
  ["xl", "sizeXl"],
] as const;
/** The pixels each size step draws at, chat text then body text: 13px design × 1.15 × the step's `UI_TEXT_SCALES`. */
const SIZE_PX = [14, 15, 16, 18, 20] as const;
const UI_SIZE_PX = [13, 14, 15, 17, 19] as const;

function sizeOptions(spoken: Text, px: readonly number[]): Option<Reading["size"]>[] {
  return SIZES.map(([value, key], i) => {
    const label = readingSectionText(key);
    return { label, spoken: readingSectionText(spoken, { label, n: px[i] ?? 0 }), value };
  });
}

/** Every control's choices, in the current language. */
function readingOptions() {
  return {
    code: [option("scroll", "scroll", "scrollSpoken"), option("wrap", "wrap", "wrapSpoken")],
    font: [
      option("mono", "fontMono", "fontMonoSpoken"),
      option("geist", "fontGeist", "fontGeistSpoken"),
      option("atkinson", "fontAtkinson", "fontAtkinsonSpoken"),
      option("literata", "fontLiterata", "fontLiterataSpoken"),
    ],
    minimapLook: [option("code", "code", "codeSpoken"), option("blocks", "blocks", "blocksSpoken")],
    navigator: [
      option("off", "off"),
      option("contents", "contents", "contentsSpoken"),
      option("minimap", "minimap", "minimapSpoken"),
    ],
    size: sizeOptions("sizePixels", SIZE_PX),
    spacing: [
      option("tight", "tight", "tightSpoken"),
      option("normal", "normalSpacing"),
      option("relaxed", "relaxed", "relaxedSpoken"),
    ],
    suggest: [option("on", "on", "onSuggestSpoken"), option("off", "off", "offSuggestSpoken")],
    ui: sizeOptions("uiSizePixels", UI_SIZE_PX),
    width: [
      option("narrow", "narrow", "narrowSpoken"),
      option("normal", "normal", "normalSpoken"),
      option("wide", "wide", "wideSpoken"),
      option("fluid", "fluid", "fluidSpoken"),
    ],
  } satisfies { readonly [K in keyof Reading]?: readonly Option<Reading[K]>[] };
}

// i18n-ignore: a shell sample drawn as code
const SAMPLE_CODE = `\`\`\`sh
launchctl kickstart -k gui/$(id -u)/io.spare-cycles.overlord.core && sleep 3 && launchctl print gui/$(id -u)/io.spare-cycles.overlord.core | grep state
\`\`\``;
// i18n-ignore: a French sample that shows the face's accents in every language
const SAMPLE_ACCENTS = "Le texte français garde ses accents, ses « guillemets » et son œuvre.";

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
  const labelId = `${id}-label`;
  const hintId = `${id}-hint`;
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2">
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="font-medium text-sm" id={labelId}>
          {label}
        </span>
        <p className="max-w-[32rem] text-pretty text-muted-foreground text-xs" id={hintId}>
          {hint}
        </p>
      </div>
      <RadioGroup
        aria-describedby={hintId}
        aria-labelledby={labelId}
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
  const options = readingOptions();
  const t = readingSectionText;
  const changed = (Object.keys(DEFAULT_READING) as (keyof Reading)[]).some(
    (k) => reading[k] !== DEFAULT_READING[k],
  );
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col divide-y">
        <Segments
          hint={t("chatSizeHint")}
          label={t("chatSize")}
          onChange={(size) => setReading({ size })}
          options={options.size}
          value={reading.size}
        />
        <Segments
          hint={t("uiSizeHint")}
          label={t("uiSize")}
          onChange={(ui) => setReading({ ui })}
          options={options.ui}
          value={reading.ui}
        />
        <Segments
          hint={t("nextMessageHint")}
          label={t("nextMessage")}
          onChange={(suggest) => setReading({ suggest })}
          options={options.suggest}
          value={reading.suggest}
        />
        <Segments
          hint={t("widthHint")}
          label={t("width")}
          onChange={(width) => setReading({ width })}
          options={options.width}
          value={reading.width}
        />
        <Segments
          hint={t("spacingHint")}
          label={t("spacing")}
          onChange={(spacing) => setReading({ spacing })}
          options={options.spacing}
          value={reading.spacing}
        />
        <Segments
          hint={t("fontHint")}
          label={t("font")}
          onChange={(font) => setReading({ font })}
          options={options.font}
          value={reading.font}
        />
        <Segments
          hint={t("codeBlocksHint")}
          label={t("codeBlocks")}
          onChange={(code) => setReading({ code })}
          options={options.code}
          value={reading.code}
        />
        <Segments
          hint={t("navigatorHint")}
          label={t("navigator")}
          onChange={(navigator) => setReading({ navigator })}
          options={options.navigator}
          value={reading.navigator}
        />
        {reading.navigator === "minimap" ? (
          <Segments
            hint={t("minimapStyleHint")}
            label={t("minimapStyle")}
            onChange={(minimapLook) => setReading({ minimapLook })}
            options={options.minimapLook}
            value={reading.minimapLook}
          />
        ) : null}
      </div>
      <figure className="flex flex-col gap-1.5">
        <figcaption className="text-muted-foreground text-xs">{t("sample")}</figcaption>
        <div className="reading chat-face rounded-xl border bg-reading px-4 py-3 text-(length:--chat-text) leading-(--chat-leading)">
          <Markdown
            image={NoImage}
            text={`${t("sampleIntro")}\n\n${SAMPLE_CODE}\n\n${SAMPLE_ACCENTS}`}
          />
        </div>
      </figure>
      <p className="text-muted-foreground text-xs">{t("kept")}</p>
      <div>
        <Button disabled={!changed} onClick={resetReading} size="sm" variant="outline">
          <RotateCcwIcon data-icon="inline-start" />
          {t("reset")}
        </Button>
      </div>
    </div>
  );
}
