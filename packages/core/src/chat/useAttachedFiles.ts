import { messageOf } from "@overlord/api/errors";
import { useRef, useState } from "react";
import { chatText } from "./chat.i18n";
import { type AddedFile, type AttachedFile, uploadRefusal } from "./files";

/** Stores `file` on the host under `name`; resolves where it went, rejects with overlordd's refusal. */
export type Upload = (file: Blob, name: string) => Promise<{ path: string; size: number }>;

type AttachedFiles = {
  readonly files: readonly AttachedFile[];
  /** Uploads each file the cap lets through; a file over it, or one overlordd refuses, is reported by name. */
  readonly attach: (added: readonly AddedFile[]) => void;
  readonly remove: (id: number) => void;
  /** Takes out the files a prompt carried: one attached while it was in flight stays for the next. */
  readonly drop: (sent: readonly AttachedFile[]) => void;
};

/**
 * The files the next prompt names, each uploaded as soon as it is added; failures go to `report`. `initial`: files a
 * kept draft already stored on the host.
 */
export function useAttachedFiles(
  report: (error: string | null) => void,
  upload: Upload,
  initial: readonly AttachedFile[] = [],
): AttachedFiles {
  const [files, setFiles] = useState<readonly AttachedFile[]>(initial);
  // As the last change left them, ahead of the render: an upload that settles reads what the others did meanwhile.
  const latest = useRef<readonly AttachedFile[]>(initial);
  const nextId = useRef(Math.max(0, ...initial.map((f) => f.id)));
  const put = (next: readonly AttachedFile[]) => {
    latest.current = next;
    setFiles(next);
  };

  const send = (file: AddedFile, id: number) => {
    upload(file, file.name).then(
      (stored) => {
        // Taken back out while it uploaded: nothing to show.
        put(
          latest.current.map((f) =>
            f.id === id ? { ...f, path: stored.path, size: stored.size } : f,
          ),
        );
      },
      (thrown: unknown) => {
        put(latest.current.filter((f) => f.id !== id));
        report(chatText("notAttached", { name: file.name, reason: messageOf(thrown) }));
      },
    );
  };

  const attach = (added: readonly AddedFile[]) => {
    report(null);
    const refusals: string[] = [];
    const accepted: { readonly entry: AttachedFile; readonly file: AddedFile }[] = [];
    for (const file of added) {
      const refused = uploadRefusal(file);
      if (refused === null) {
        nextId.current += 1;
        const entry = {
          id: nextId.current,
          name: file.name,
          path: null,
          size: file.size,
          type: file.type,
        };
        accepted.push({ entry, file });
      } else {
        refusals.push(refused);
      }
    }
    if (accepted.length > 0) {
      put([...latest.current, ...accepted.map((a) => a.entry)]);
      for (const { entry, file } of accepted) {
        send(file, entry.id);
      }
    }
    if (refusals.length > 0) {
      report(refusals.join(" "));
    }
  };

  return {
    attach,
    drop: (sent) => {
      const ids = new Set(sent.map((file) => file.id));
      put(latest.current.filter((file) => !ids.has(file.id)));
    },
    files,
    remove: (id) => put(latest.current.filter((file) => file.id !== id)),
  };
}
