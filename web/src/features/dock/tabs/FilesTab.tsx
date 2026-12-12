import { currentFile } from "@overlord/core/dock/state";
import { FilePanel } from "@/features/files/FilePanel";
import { useDock } from "../DockProvider";

/** The Files tab's body: the file the tab's history is on. */
export function FilesTab() {
  const { state } = useDock();
  const open = currentFile(state.files);
  return open === null ? null : <FilePanel line={open.line} path={open.file} />;
}
