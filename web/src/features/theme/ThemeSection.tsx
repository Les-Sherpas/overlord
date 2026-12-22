import { BUILTIN_THEMES } from "@overlord/core/theme/builtins";
import { exportThemeYaml } from "@overlord/core/theme/themeExport";
import { MAX_CUSTOM_THEMES, replacesCustom } from "@overlord/core/theme/themeStore";
import type { Theme } from "@overlord/core/theme/themeTokens";
import {
  describeIssue,
  MAX_THEME_YAML_CHARS,
  parseThemeYaml,
  type ThemeIssue,
} from "@overlord/core/theme/themeYaml";
import { DownloadIcon, Trash2Icon, UploadIcon } from "lucide-react";
import { useId, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";
import { Callout } from "@/components/molecules/Callout";
import { useAnnouncer } from "@/lib/announce";
import { revokingUrl } from "@/lib/blobUrl";
import {
  colourThemesNow,
  keepColourTheme,
  removeColourTheme,
  selectColourTheme,
  useColourThemes,
} from "./colourTheme";

/** A file the picker hands over is read only up to this size: four bytes a character is the most UTF-8 spends. */
const MAX_FILE_BYTES = MAX_THEME_YAML_CHARS * 4;

type Refusal = { readonly file: string; readonly issues: readonly string[] };

/** Three dots of a theme's own dark colours: its ground, its card and its accent. */
function Swatch({ theme }: { readonly theme: Theme }) {
  return (
    <span aria-hidden="true" className="flex shrink-0 -space-x-1">
      {[theme.dark.background, theme.dark.card, theme.dark.primary].map((colour, i) => (
        <span
          className="size-3.5 rounded-full border border-border-strong"
          // biome-ignore lint/suspicious/noArrayIndexKey: three fixed dots
          key={i}
          style={{ backgroundColor: colour }}
        />
      ))}
    </span>
  );
}

function ThemeItem({ theme }: { readonly theme: Theme }) {
  return (
    <SelectItem value={theme.id}>
      <span className="flex items-center gap-2">
        <Swatch theme={theme} />
        {theme.name}
      </span>
    </SelectItem>
  );
}

function download(name: string, text: string): void {
  const url = revokingUrl(new Blob([text], { type: "text/yaml" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
}

/**
 * Settings → Appearance → Colour theme: pick one of a built-in theme or a custom one, import a theme from a
 * YAML file, export the one in use, remove a custom one. There is no colour editor: a theme is edited in a text editor
 * and imported again. Kept in this browser; the choice applies at once to every open tab.
 */
export function ThemeSection() {
  const { active, customs } = useColourThemes();
  const input = useRef<HTMLInputElement>(null);
  const latestRead = useRef(0);
  const id = useId();
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [replacing, setReplacing] = useState<Theme | null>(null);
  const [status, announce] = useAnnouncer();
  const isCustom = customs.some((t) => t.id === active.id);

  const keep = (theme: Theme, file: string) => {
    const failed = keepColourTheme(theme);
    if (failed === null) {
      setRefusal(null);
      setReplacing(null);
      announce(`Imported ${theme.name} and switched to it.`);
      return;
    }
    const why =
      failed === "full"
        ? `You can keep ${MAX_CUSTOM_THEMES} custom themes: remove one, then import this again.`
        : "This browser refused to store the theme (private mode or a full store).";
    setRefusal({ file, issues: [why] });
  };

  const read = async (file: File) => {
    const selection = ++latestRead.current;
    setReplacing(null);
    setRefusal(null);
    if (file.size > MAX_FILE_BYTES) {
      setRefusal({ file: file.name, issues: [`The file is ${file.size} bytes, over the limit.`] });
      return;
    }
    let text: string;
    try {
      text = await file.text();
    } catch {
      if (selection === latestRead.current) {
        setRefusal({
          file: file.name,
          issues: ["This browser could not read the file. Try selecting it again."],
        });
      }
      return;
    }
    if (selection !== latestRead.current) {
      return;
    }
    const result = parseThemeYaml(text);
    if (!result.ok) {
      setRefusal({
        file: file.name,
        issues: result.issues.map((i: ThemeIssue) => describeIssue(i)),
      });
    } else if (replacesCustom(colourThemesNow().customs, result.theme)) {
      setReplacing(result.theme);
    } else {
      keep(result.theme, file.name);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-1">
        <div className="flex min-w-0 flex-col gap-0.5">
          <span className="font-medium" id={`${id}-label`}>
            Colour theme
          </span>
          <p
            className="max-w-measure-hint text-pretty text-muted-foreground text-sm"
            id={`${id}-hint`}
          >
            Five themes are built in. A theme is a YAML file: export one to see every colour, edit
            it in a text editor and import it back.
          </p>
        </div>
        <Select
          onValueChange={(next) => next !== null && selectColourTheme(next)}
          value={active.id}
        >
          <SelectTrigger
            aria-describedby={`${id}-hint`}
            aria-labelledby={`${id}-label`}
            className="w-56 max-w-full"
          >
            <SelectValue className="min-w-0">
              {() => (
                <span className="flex items-center gap-2 truncate">
                  <Swatch theme={active} />
                  {active.name}
                </span>
              )}
            </SelectValue>
          </SelectTrigger>
          <SelectContent>
            <SelectGroup>
              <SelectLabel>Built in</SelectLabel>
              {BUILTIN_THEMES.map((theme) => (
                <ThemeItem key={theme.id} theme={theme} />
              ))}
            </SelectGroup>
            {customs.length === 0 ? null : (
              <SelectGroup>
                <SelectLabel>Imported</SelectLabel>
                {customs.map((theme) => (
                  <ThemeItem key={theme.id} theme={theme} />
                ))}
              </SelectGroup>
            )}
          </SelectContent>
        </Select>
      </div>
      <div className="flex flex-wrap gap-2">
        <Button onClick={() => input.current?.click()} size="dense" variant="outline">
          <UploadIcon data-icon="inline-start" />
          Import YAML
        </Button>
        <Button
          onClick={() => download(`${active.id}.yaml`, exportThemeYaml(active))}
          size="dense"
          variant="outline"
        >
          <DownloadIcon data-icon="inline-start" />
          Export YAML
        </Button>
        <Button
          disabled={!isCustom}
          onClick={() => {
            removeColourTheme(active.id);
            announce(`Removed ${active.name}.`);
          }}
          size="dense"
          variant="outline"
        >
          <Trash2Icon data-icon="inline-start" />
          Remove
        </Button>
        <input
          accept=".yaml,.yml,text/yaml,application/yaml,text/plain"
          aria-label="Theme file"
          className="sr-only"
          data-testid="theme-file"
          onChange={(event) => {
            const file = event.currentTarget.files?.[0];
            // The same file picked again is a change too.
            event.currentTarget.value = "";
            if (file !== undefined) {
              void read(file);
            }
          }}
          ref={input}
          tabIndex={-1}
          type="file"
        />
      </div>
      {refusal === null ? null : (
        <Callout
          onDismiss={{ dismiss: () => setRefusal(null), label: "Dismiss the import error" }}
          title={`${refusal.file} was not imported`}
          tone="fault"
        >
          <ul className="list-disc pl-4">
            {refusal.issues.map((issue) => (
              <li key={issue}>{issue}</li>
            ))}
          </ul>
        </Callout>
      )}
      {replacing === null ? null : (
        <Callout title={`Replace ${replacing.name}?`} tone="note">
          <p>
            An imported theme with this name is already kept. To keep both, cancel and change the
            name in the file.
          </p>
          <div className="mt-2 flex gap-2">
            <Button onClick={() => keep(replacing, replacing.name)} size="dense" variant="outline">
              Replace
            </Button>
            <Button onClick={() => setReplacing(null)} size="dense" variant="ghost">
              Cancel
            </Button>
          </div>
        </Callout>
      )}
      <p className="sr-only" role="status">
        {status}
      </p>
    </div>
  );
}
