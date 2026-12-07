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

/**
 * The webview's default page menu is not an app menu: text fields and
 * copyable data keep the native edit menu, everything else belongs to the app.
 * File drops are handled by Tauri, so text, links and images dropped on the
 * page neither insert nor navigate.
 */
export function installWebviewGuards(): void {
  document.addEventListener("contextmenu", (event) => {
    if (!isEditableTarget(event.target)) event.preventDefault();
  });
  document.addEventListener("dragover", (event) => event.preventDefault());
  document.addEventListener("drop", (event) => event.preventDefault());
}
