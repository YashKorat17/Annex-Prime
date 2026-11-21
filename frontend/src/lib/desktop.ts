// AnnexOne Desktop, the Windows app, shows this web app in its main window and marks the page with window.annexoneDesktop
// (its lib.rs desktop_script). The app's own Settings window holds what runs on that computer: its print queue, layouts,
// print settings, printers, scale and updates. /desktop opens it (router go): /desktop/<page> at a page (queue, layouts,
// print, printers, scale, account, settings). Anywhere else desktop is undefined and nothing here shows.
type Desktop = { version: string; settings(page?: string): void };
export const desktop = (globalThis as { annexoneDesktop?: Desktop }).annexoneDesktop;
