import { createFileRoute } from "@tanstack/react-router";
import { useEffect } from "react";
import { Gate } from "@/components/templates/Gate";
import { resetServiceWorker } from "@/pwa";

export const Route = createFileRoute("/sw-reset")({ component: SwReset });

/**
 * The service worker's kill switch, reachable signed out: drop the worker and its cached shell, then open Overlord
 * from overlordd as if it had never been installed. The next load registers a fresh worker.
 */
function SwReset() {
  useEffect(() => {
    void resetServiceWorker()
      .catch(() => {
        // Whatever the browser refused stays; the reload still comes from overlordd's network answer first.
      })
      .then(() => window.location.replace("/"));
  }, []);
  return (
    <Gate
      description="Removing this device's offline copy of Overlord, then opening it fresh from your Mac."
      title="Resetting Overlord"
    />
  );
}
