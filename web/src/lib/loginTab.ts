import type { LoginTarget } from "@overlord/core/settings/mcpServers";

/**
 * A login's authorization page opens in a new tab, opened in the click itself so the browser lets it and given its
 * address once overlordd answers. A refused tab leaves the page to this one; the tab keeps no opener, so the
 * authorization page cannot steer this one.
 */
export function openLoginTab(): LoginTarget {
  const tab = window.open("", "_blank");
  return {
    cancel: () => tab?.close(),
    show: (url) => {
      if (tab === null) {
        window.location.assign(url);
      } else {
        // Still this origin's blank page, so its opener can be cut.
        tab.opener = null;
        tab.location.href = url;
      }
    },
  };
}
