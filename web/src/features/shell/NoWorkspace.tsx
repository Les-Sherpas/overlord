import type { WorkspaceListing } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";
import { Link } from "@tanstack/react-router";
import { useId } from "react";
import { PageHeader } from "@/components/page/PageHeader";
import { buttonVariants } from "@/components/ui/button";
import { shellText } from "./shell.i18n";

/**
 * What every page shows for a project overlordd records no workspace for: that it has none, the workspaces it does record (each
 * switches the page to it), and the link to the setup that creates one.
 */
export function NoWorkspace({
  project,
  workspaces,
}: {
  readonly project: string;
  readonly workspaces: WorkspaceListing[];
}) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="flex flex-col gap-4 text-sm">
      <PageHeader
        headingId={id}
        title={shellText("noWorkspace", { project, workspace: word(NO_VOCAB, "workspace") })}
      />
      <Link
        className={buttonVariants({ className: "self-start", size: "sm" })}
        search={{ project }}
        to="/setup"
      >
        {shellText("setUp", { project })}
      </Link>
      {workspaces.length === 0 ? null : (
        <div className="flex flex-col gap-1">
          <p>
            {shellText("workspacesHere", {
              workspaces: word(NO_VOCAB, "workspace", { many: true, sentence: true }),
            })}
          </p>
          <ul className="flex flex-col gap-0.5">
            {workspaces.map((r) => (
              <li className="flex gap-2" key={r.key}>
                <Link className="font-medium hover:underline" search={{ project: r.key }} to="/">
                  {r.name ?? r.key}
                </Link>
                {r.name === null ? null : <span className="text-muted-foreground">{r.key}</span>}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
