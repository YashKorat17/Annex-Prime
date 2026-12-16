// The two print shortcuts of this computer (Settings → Printing → Print shortcuts), kept in this browser: Print opens the print
// window for the page's document (its PDF, made for paper, never a picture of the screen); Direct print sends it straight to its
// printer through AnnexOne Desktop (Instant Print), with no window. App.svelte turns them into the annex:print and
// annex:instant-print events a printable page listens for.
const saved = 'annexone-print-keys';
export const printKeyDefaults = { print: 'Ctrl+P', direct: 'Ctrl+Shift+P' };
export const printKeys = $state((() => { try { return { ...printKeyDefaults, ...JSON.parse(localStorage.getItem(saved) || '{}') } as typeof printKeyDefaults; } catch { return { ...printKeyDefaults }; } })());
export function setPrintKey(which: keyof typeof printKeyDefaults, name: string) { printKeys[which] = name; try { localStorage.setItem(saved, JSON.stringify(printKeys)); } catch { /* no storage */ } }

/** A key press by name, as Settings shows it: Ctrl+Shift+P, Alt+F7, F12 (Cmd counts as Ctrl); '' for a modifier alone. */
export function keyName(e: KeyboardEvent) {
 const k = /^Key([A-Z])$/.exec(e.code)?.[1] ?? /^Digit(\d)$/.exec(e.code)?.[1] ?? (/^F\d{1,2}$/.test(e.code) ? e.code : ['Control', 'Shift', 'Alt', 'Meta'].includes(e.key) ? '' : e.key.length === 1 ? e.key.toUpperCase() : e.key);
 return k ? [e.ctrlKey || e.metaKey ? 'Ctrl' : '', e.altKey ? 'Alt' : '', e.shiftKey ? 'Shift' : '', k].filter(Boolean).join('+') : '';
}
/** A shortcut must hold Ctrl or Alt, or be a function key, so typing in a field never prints. */
export const usableKey = (name: string) => /(^|\+)(Ctrl|Alt)\+/.test(name) || /(^|\+)F\d{1,2}$/.test(name);
