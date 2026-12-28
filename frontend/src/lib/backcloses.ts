// On an Android phone the Back button (or gesture) closes what is open over the page, a dialog, a menu, a list of choices, as in
// every other app there, instead of leaving the page under it with a form half filled in. The browser itself keeps count of what
// is open (CloseWatcher), so nothing is added to the history. Where it has no such count, Escape and the cross close them as before.
interface Watcher { onclose: (() => void) | null; destroy(): void }
const Watch = (globalThis as { CloseWatcher?: new () => Watcher }).CloseWatcher;
/** Put on the content of each kind of thing that opens over the page: {@attach backCloses}. */
export function backCloses(): void | (() => void) {
 if (!Watch || !matchMedia('(pointer: coarse)').matches) return;
 const open = new Watch();
 // As Escape does it: the one on top goes first, and one that must be answered stays.
 open.onclose = () => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); };
 return () => open.destroy();
}
