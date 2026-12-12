import { fileSearch } from "@overlord/core/files/search";
import { z } from "zod";

/** What the right dock keeps in the URL of any page: the open file (`file`, `line`) and the open artifact. A bad value reads as none. */
export const dockSearch = z.object({
  ...fileSearch.shape,
  artifact: z.string().min(1).optional().catch(undefined),
});
