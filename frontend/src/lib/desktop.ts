// AnnexOne Desktop, the Windows app, shows this web app in its main window and marks the page with window.annexoneDesktop
// (its lib.rs desktop_script). The app's own Settings window holds what runs on that computer: its print queue, layouts,
// printers, scale and updates. /desktop opens it (router go): /desktop/<page> at a page (queue, layouts, printers, scale,
// account, settings). Anywhere else desktop is undefined and nothing here shows.
//
// From 1.7 the app's windows have no Windows frame: frame is true and window minimizes, maximizes (or restores) and closes
// the main window. This page then draws the window's title bar itself (DesktopFrame.svelte): the round buttons and a strip
// that drags the window, above the app's own header. The app before 1.7 has its Windows frame and neither.
//
// From 1.14 the page talks to the app on its own computer, never round the server: deviceId is this computer's printing
// device (Settings → Printing & I/O Devices), call('print', { job }) prints a job here at once (printroute.ts), and each
// reading of a scale or scanner on this computer's COM port comes as an annexone:input event (scale.svelte.ts) the moment it
// is read; the app still sends it to the server for the company's other computers.
//
// An app that sets downloads tells the page of every download itself, once the file is on the disk: an annexone:download event
// with { path, name, ok } (waiting.svelte.ts shows where it is), and call('reveal', { path }) opens its folder with the file
// picked. An older one keeps them in the computer's Downloads folder, and the page says that.
type Desktop = { version: string; downloads?: boolean; settings(page?: string): void; newWindow?(path?: string): void; notify?(title: string, body: string, id?: string): void; frame?: boolean; window?: { minimize(): void; maximize(): void; close(): void };
 deviceId?: string; call?(kind: string, body?: Record<string, unknown>): Promise<{ message?: string } & Record<string, unknown>> };
export const desktop = (globalThis as { annexoneDesktop?: Desktop }).annexoneDesktop;
/** The app draws no frame of its own: this page draws the title bar. */
export const desktopFrame = !!(desktop?.frame && desktop.window);
// The class makes room for the title bar before the first page draws (app.css: --titlebar-h).
if (desktopFrame) document.documentElement.classList.add('desktop-frame');
