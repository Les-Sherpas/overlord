import { settingsQuery } from "@overlord/api/settings/query";
import {
  legacyTarget,
  type SettingsSection,
  settingsSections,
} from "@overlord/core/settings/sections";
import { createFileRoute, redirect, useNavigate } from "@tanstack/react-router";
import { z } from "zod";
import { SettingsPage } from "@/features/settings/SettingsPage";

/**
 * `/settings`: the settings page, its section and its search in the URL (`?section=merge&q=lane`; no section is the
 * page's start). `tab` and `changed` are from when the settings were a page of tabs: a link carrying either lands on
 * the section it pointed at.
 */
export const Route = createFileRoute("/_authed/settings")({
  validateSearch: z.object({
    changed: z.literal(1).optional().catch(undefined),
    q: z.string().optional().catch(undefined),
    section: z.string().optional().catch(undefined),
    tab: z.string().optional().catch(undefined),
  }),
  beforeLoad: async ({ context, search }) => {
    if (search.tab === undefined && search.changed === undefined) {
      return;
    }
    let sections: SettingsSection[] = [];
    if (search.tab !== undefined) {
      // A failed read resolves no section: the page opens at its start.
      sections = await context.queryClient
        .ensureQueryData(settingsQuery(search.project))
        .then(settingsSections)
        .catch(() => []);
    }
    throw redirect({
      replace: true,
      search: { project: search.project, ...legacyTarget(search, sections) },
      to: "/settings",
    });
  },
  loaderDeps: ({ search }) => ({ project: search.project }),
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(settingsQuery(deps.project));
  },
  component: Settings,
});

function Settings() {
  const { project, q, section } = Route.useSearch();
  const navigate = useNavigate({ from: Route.fullPath });
  return (
    <SettingsPage
      onQuery={(next) =>
        navigate({
          replace: true,
          search: (prev) => ({ ...prev, q: next === "" ? undefined : next }),
        })
      }
      // A section is a place of its own: Back returns to the one before (on a phone, to the list).
      onSection={(id) =>
        navigate({ search: (prev) => ({ ...prev, section: id === "" ? undefined : id }) })
      }
      project={project}
      query={q ?? ""}
      section={section ?? ""}
    />
  );
}
