import "@fontsource-variable/inter";
import "./styles/app.css";
import "./styles/motion.css";

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { HashRouter } from "react-router-dom";
import AppErrorBoundary from "./app/AppErrorBoundary";
import QuickSearchPanel from "./features/search/QuickSearchPanel";
import installInputModality from "./lib/inputModality";
import installScrollEdges from "./lib/scrollEdges";
import installSmoothScroll from "./lib/smoothScroll";
import { installWebviewGuards } from "./lib/webviewGuards";
import "./i18n";

installWebviewGuards();
installInputModality();
installScrollEdges();
installSmoothScroll();

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 4_000,
      refetchOnWindowFocus: false,
      retry: 1,
    },
  },
});

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <HashRouter>
        <AppErrorBoundary>
          <QuickSearchPanel />
        </AppErrorBoundary>
      </HashRouter>
    </QueryClientProvider>
  </StrictMode>,
);
