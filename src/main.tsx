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
import { installInteractionOrigin } from "./lib/interactionOrigin";
import { adoptStartupQueries } from "./lib/startupQueries";
import "./i18n";

function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    Boolean(
      target.closest(
        'input, textarea, select, [contenteditable="true"], [role="textbox"], .selectable',
      ),
    )
  );
}

// The webview's default page menu is not an app menu. Text fields and copyable
// data keep the native edit menu; everything else is handled by the app.
document.addEventListener("contextmenu", (event) => {
  if (!isEditableTarget(event.target)) event.preventDefault();
});

// File drops are intercepted by Tauri and handled by onDragDropEvent. These
// guards stop text, links, and images from being inserted or navigating.
document.addEventListener("dragover", (event) => event.preventDefault());
document.addEventListener("drop", (event) => event.preventDefault());

installInputModality();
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
