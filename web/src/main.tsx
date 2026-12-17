import { configureApi } from "@overlord/api/client";
import { isClientError } from "@overlord/api/errors";
import { setHtmlParser } from "@overlord/core/asks/htmlParser";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRouter, RouterProvider } from "@tanstack/react-router";
import { LazyMotion, MotionConfig } from "motion/react";
import { ThemeProvider } from "next-themes";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { stopIosFocusZoom } from "@/lib/iosFocusZoom";
import { LanguageTree, startLanguage } from "@/lib/language";
import { restoreAfterReload } from "@/lib/visitState";
import { startVisualViewport } from "@/lib/visualViewport";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { RouteError, RoutePending } from "./components/RouteError";
import { TooltipProvider } from "./components/ui/tooltip";
import { NotifyLayer } from "./features/notify/NotifyLayer";
import { startReading } from "./features/reading/reading";
import { startColourTheme } from "./features/theme/colourTheme";
import { browserHtmlParser } from "./htmlParser";
import { loadMotionFeatures } from "./lib/motion";
import { webPlatform } from "./platform";
import { captureInstallPrompt, registerServiceWorker } from "./pwa";
import { routeTree } from "./routeTree.gen";
import "./index.css";

/**
 * One retry, so a failing read says so in about a second rather than after three backed-off attempts, and none for a
 * 4xx: overlordd refused the request itself and would refuse it again.
 */
const queryClient = new QueryClient({
  defaultOptions: {
    queries: { retry: (failures, error) => failures < 1 && !isClientError(error) },
  },
});
configureApi(webPlatform, queryClient);
setHtmlParser(browserHtmlParser);

const router = createRouter({
  context: { queryClient },
  defaultErrorComponent: RouteError,
  // A link starts its page's reads on hover or focus, so a click finds them under way.
  defaultPreload: "intent",
  defaultPendingComponent: RoutePending,
  defaultPreloadStaleTime: 0,
  routeTree,
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}

const root = document.getElementById("root");
if (!root) throw new Error("#root missing from index.html");

captureInstallPrompt();
restoreAfterReload();
startLanguage();
startReading();
startColourTheme();
startVisualViewport();
stopIosFocusZoom();

createRoot(root).render(
  <StrictMode>
    <ThemeProvider
      attribute="class"
      storageKey="overlord-theme"
      defaultTheme="system"
      enableSystem={true}
      disableTransitionOnChange={true}
    >
      {/* `strict`: only the light `m` components, so the full `motion` bundle never slips in. For a reader who asked for
          less motion, Motion drops movement and keeps fades, as `index.css` does for CSS. */}
      <LazyMotion features={loadMotionFeatures} strict={true}>
        <MotionConfig reducedMotion="user">
          <TooltipProvider delay={300}>
            <ErrorBoundary>
              <QueryClientProvider client={queryClient}>
                <LanguageTree>
                  <RouterProvider router={router} />
                  <NotifyLayer />
                </LanguageTree>
              </QueryClientProvider>
            </ErrorBoundary>
          </TooltipProvider>
        </MotionConfig>
      </LazyMotion>
    </ThemeProvider>
  </StrictMode>,
);

registerServiceWorker(queryClient);
