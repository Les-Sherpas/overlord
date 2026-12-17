/**
 * A scout row's icon, at the row's left: the source's uploaded picture or its logo. Clicking it opens the file
 * picker; the picked image is redrawn as a square PNG (`rasterize`) and uploaded, and every mark of that source shows
 * it. With a picture uploaded, Reset brings the logo back.
 */

import type { SourceIcon } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useSourceIconWrites } from "@overlord/api/settings/sourceIcon";
import { useSourceIcons } from "@overlord/api/sources";
import { Announce } from "@overlord/core/settings/announce";
import { sourceLabel } from "@overlord/core/sources";
import { PencilIcon } from "lucide-react";
import { useContext, useRef } from "react";
import { SourceGlyph } from "@/components/SourceMark";
import { ACCEPTED, base64Of, checkPick, rasterize } from "./rasterize";
import { sourceIconButtonText } from "./SourceIconButton.i18n";

export function SourceIconButton({
  channel,
  project,
  onError,
}: {
  /** A scout's source; the API refuses any other. */
  readonly channel: SourceIcon["source"];
  readonly project: string;
  /** Says why a pick or a write failed, `null` once one succeeds; the row shows it with its own errors. */
  readonly onError: (message: string | null) => void;
}) {
  const announce = useContext(Announce);
  const input = useRef<HTMLInputElement>(null);
  const icon = useSourceIcons(project).get(channel) ?? null;
  const label = sourceLabel(channel);
  const { reset, upload } = useSourceIconWrites<File>({
    encode: async (file) => base64Of(await rasterize(file)),
    onChanged: () => {
      onError(null);
      announce(sourceIconButtonText("changed", { source: label }));
    },
    onFailed: (e) => onError(messageOf(e)),
    onReset: () => {
      onError(null);
      announce(sourceIconButtonText("wasReset", { source: label }));
    },
    project,
    source: channel,
  });
  const busy = upload.isPending || reset.isPending;
  const change = sourceIconButtonText("change", { source: label });
  const picked = (file: File | undefined) => {
    if (file === undefined) {
      return;
    }
    const refusal = checkPick(file);
    if (refusal === null) {
      upload.mutate(file);
    } else {
      onError(refusal);
    }
  };
  return (
    <div className="flex shrink-0 flex-col items-center gap-0.5">
      <button
        aria-busy={busy}
        aria-label={change}
        className="group/icon relative inline-flex items-center justify-center rounded-full outline-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-progress pointer-coarse:size-11"
        disabled={busy}
        onClick={() => input.current?.click()}
        title={change}
        type="button"
      >
        <SourceGlyph channel={channel} decorative={true} icon={icon} size="md" />
        <span
          aria-hidden="true"
          className="absolute inset-0 m-auto inline-flex size-8 items-center justify-center rounded-full bg-background/75 text-foreground opacity-0 transition-opacity group-hover/icon:opacity-100 group-focus-visible/icon:opacity-100 group-aria-busy/icon:opacity-100 pointer-coarse:inset-auto pointer-coarse:top-0 pointer-coarse:right-0 pointer-coarse:m-0 pointer-coarse:size-4 pointer-coarse:bg-background pointer-coarse:opacity-100 pointer-coarse:ring-1 pointer-coarse:ring-border"
        >
          <PencilIcon className="size-3.5 pointer-coarse:size-2.5" />
        </span>
      </button>
      <input
        accept={ACCEPTED.join(",")}
        className="sr-only"
        data-testid={`icon-file-${channel}`}
        onChange={(e) => {
          picked(e.currentTarget.files?.[0]);
          // The same file picked again is a change too.
          e.currentTarget.value = "";
        }}
        tabIndex={-1}
        type="file"
        aria-hidden="true"
      />
      {icon === null ? null : (
        <button
          aria-label={sourceIconButtonText("resetLabel", { source: label })}
          className="rounded-sm px-1 text-2xs text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 pointer-coarse:min-h-11 pointer-coarse:min-w-11"
          disabled={busy}
          onClick={() => reset.mutate()}
          type="button"
        >
          {sourceIconButtonText("reset")}
        </button>
      )}
    </div>
  );
}
