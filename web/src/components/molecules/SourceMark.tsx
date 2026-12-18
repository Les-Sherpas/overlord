import { useSourceIcons } from "@overlord/api/sources";
import { Ctx } from "@overlord/core/panel/context";
import { useContext } from "react";
import { SourceGlyph, type SourceSize } from "@/components/atoms/SourceGlyph";

/** One channel's mark, with the workspace's uploaded icon when there is one. */
export function SourceMark({
  channel,
  size = "sm",
  decorative = false,
}: {
  readonly channel: string;
  readonly size?: SourceSize;
  readonly decorative?: boolean;
}) {
  const project = useContext(Ctx)?.project ?? null;
  const icons = useSourceIcons(project);
  return (
    <SourceGlyph
      channel={channel}
      decorative={decorative}
      icon={icons.get(channel) ?? null}
      size={size}
    />
  );
}

/** A todo's channels as overlapping marks, each named by its source. */
export function SourceMarks({ channels }: { readonly channels: readonly string[] }) {
  return (
    <span className="flex -space-x-1.5">
      {channels.map((c) => (
        <SourceMark channel={c} key={c} />
      ))}
    </span>
  );
}
