import "@fontsource-variable/inter";
import "./styles/app.css";
import "./styles/motion.css";

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { HashRouter } from "react-router-dom";
import App from "./app/App";
import AppErrorBoundary from "./app/AppErrorBoundary";
import installInputModality from "./lib/inputModality";
import installScrollEdges from "./lib/scrollEdges";
import installSmoothScroll from "./lib/smoothScroll";
import { installWebviewGuards } from "./lib/webviewGuards";
import { installInteractionOrigin } from "./lib/interactionOrigin";
import { adoptStartupQueries } from "./lib/startupQueries";
import "./i18n";

installWebviewGuards();
installInputModality();
installScrollEdges();
installSmoothScroll();
installInteractionOrigin();

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 4_000,
      refetchOnWindowFocus: false,
      retry: 1,
    },
  },
});
adoptStartupQueries(queryClient);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <HashRouter>
        <AppErrorBoundary>
          <App />
        </AppErrorBoundary>
      </HashRouter>
    </QueryClientProvider>
  </StrictMode>,
);
