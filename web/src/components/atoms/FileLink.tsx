import { type ResolvedFile, useResolvedFiles } from "@overlord/api/files/resolve";
import { FileTextIcon } from "lucide-react";
import { createContext, type ReactNode, use } from "react";
import { Button } from "@/components/atoms/Button";
import { InlineCode } from "@/components/atoms/InlineCode";
import { Tip } from "@/components/atoms/Tooltip";

/** What a message's links need: the paths resolved for it, by what the session wrote, and how to open one. */
type FileLinks = {
  readonly resolved: ReadonlyMap<string, ResolvedFile>;
  readonly open: (file: ResolvedFile) => void;
};

/** How the chat opens a file in its panel; null outside a chat, where paths stay plain text. */
export const FileOpener = createContext<((file: ResolvedFile) => void) | null>(null);

const Links = createContext<FileLinks | null>(null);

/** The links `Markdown` draws for this message; null when the message resolved none. */
export function useFileLinks(): FileLinks | null {
  return use(Links);
}

/**
 * The candidates of one message, resolved in one call (`POST /api/files/resolve`), cached a minute; none asked when
 * there is no candidate or no chat to open them in.
 */
export function useResolved(
  session: string,
  project: string | undefined,
  candidates: readonly string[],
): ReadonlyMap<string, ResolvedFile> {
  const opener = use(FileOpener);
  const read = useResolvedFiles(session, project, candidates, opener !== null);
  return new Map((read.data?.files ?? []).map((file) => [file.path, file]));
}

/** `children` with `resolved` as their links, opening through the chat's opener. */
export function FileLinksProvider({
  resolved,
  children,
}: {
  readonly resolved: ReadonlyMap<string, ResolvedFile>;
  readonly children: ReactNode;
}) {
  const opener = use(FileOpener);
  if (opener === null || resolved.size === 0) {
    return children;
  }
  return <Links value={{ open: opener, resolved }}>{children}</Links>;
}

/** A path drawn as the link that opens it in the side panel; `code` keeps the inline-code look it was written in. */
export function FileLink({
  file,
  open,
  code,
  children,
}: {
  readonly file: ResolvedFile;
  readonly open: (file: ResolvedFile) => void;
  readonly code: boolean;
  readonly children: ReactNode;
}) {
  return (
    <Tip text={`Open ${file.resolved} in the side panel`}>
      <Button
        className="inline cursor-pointer text-left text-prose-link underline decoration-prose-link/40 decoration-[0.06em] underline-offset-[0.2em] [overflow-wrap:anywhere] hover:decoration-prose-link"
        onClick={() => open(file)}
        variant="bare"
      >
        {code ? (
          <InlineCode variant="prose">{children}</InlineCode>
        ) : (
          <>
            <FileTextIcon aria-hidden="true" className="mr-0.5 inline size-3.5 align-[-0.15em]" />
            {children}
          </>
        )}
      </Button>
    </Tip>
  );
}
