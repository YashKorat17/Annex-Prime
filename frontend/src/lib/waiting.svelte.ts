import { tick } from 'svelte';
import { toast } from 'svelte-sonner';
import { desktop } from './desktop';
// What the app shows while it waits: a small Apple-style spinner on the button that started a request, and a panel over the
// page while a PDF or another download is made. All of it works from this one place: api.ts tells every request here
// (onButton), pdf.ts every PDF (preparing), whatever ends in a file its whole making (downloading), and a file the browser
// takes from the server by itself its start (takeFile). Every file that has arrived is said here too (saved). app.css draws the
// spinner ([data-loading]).
const still = () => {};
const pressable = 'button[data-slot="button"], a[download]';
let pressed: HTMLElement | null = null, pressedAt = 0;
const held = new WeakMap<HTMLElement, number>();
// The buttons of downloads under way: a second press on one, by mouse or keyboard, does nothing.
const taken = new WeakSet<HTMLElement>();
const press = (target: EventTarget | null | undefined) => {
 pressed = target instanceof Element ? target.closest<HTMLElement>(pressable) : null;
 pressedAt = performance.now();
};
// Keeps a button waiting, its spinner showing after `wait` ms, until the answer is called and `after` ms have passed.
function hold(b: HTMLElement, wait: number) {
 held.set(b, (held.get(b) ?? 0) + 1);
 const show = setTimeout(() => b.setAttribute('data-loading', ''), wait);
 return (after = 60) => setTimeout(() => {
  const n = (held.get(b) ?? 1) - 1;
  held.set(b, n);
  clearTimeout(show);
  if (!n) { b.removeAttribute('data-loading'); taken.delete(b); }
 }, after);
}
if (typeof document !== 'undefined') {
 document.addEventListener('click', e => {
  const at = e.target instanceof Element ? e.target : null, a = at?.closest<HTMLAnchorElement>('a[download]');
  // takeFile's own link, which the browser follows as it is.
  if (a?.dataset.take !== undefined) return;
  const b = at?.closest<HTMLElement>(pressable);
  if (b && taken.has(b)) { e.preventDefault(); e.stopImmediatePropagation(); return; }
  press(at);
  // A plain link to what the page made itself (a QR code, a drawn picture) is a file the moment it is pressed.
  if (a && /^(blob|data):$/.test(a.protocol)) { const name = a.download; setTimeout(() => saved(name)); return; }
  // Every plain link to a file on the server downloads through takeFile, so it waits as the buttons do.
  if (!a || a.origin !== location.origin || !a.pathname.startsWith('/api/') || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  e.preventDefault();
  void takeFile(a.href, a.download);
 }, true);
 // Enter in a form submits it through its button, which some browsers do with no click on it.
 document.addEventListener('submit', e => press((e as SubmitEvent).submitter), true);
}
// A request belongs to the button pressed just before it, or to one still waiting when it changes something (a save in
// several steps); what the app reloads by itself behind a save keeps no button waiting. Call the answer when it ends.
export function onButton(method: string): () => void {
 const b = pressed;
 if (!b || (performance.now() - pressedAt > 400 && !(held.get(b) && method !== 'GET'))) return still;
 // A quick reply shows no spinner, which would only flicker. The next step of the same press starts right after this one's
 // reply, so the button waits a moment before it lets go.
 const go = hold(b, 120);
 return () => go();
}
// What is being made now, newest last; the panel (PreparingPDF.svelte) names it while there is something.
type Made = 'PDF' | 'download';
export const making = $state<{ now: Made[] }>({ now: [] });
function show(what: Made) {
 making.now.push(what);
 return () => { const i = making.now.lastIndexOf(what); if (i >= 0) making.now.splice(i, 1); };
}
// Drawing a PDF keeps the page busy to its end, so the panel gets its turn to appear first. A tab in the background draws
// nothing and has no frames to wait for.
const painted = async () => { await tick(); if (document.visibilityState === 'visible') await new Promise<void>(done => requestAnimationFrame(() => setTimeout(done))); };
export const preparing = <A extends unknown[], R>(make: (...args: A) => Promise<R>) => async (...args: A): Promise<R> => {
 const done = onButton('GET'), hide = show('PDF');
 try { await painted(); return await make(...args); } finally { hide(); done(); }
};
const going = new Set<string>();
/** Everything between the press and the file: loading what a PDF is drawn with, the lists it needs, the drawing itself. The pressed
 * button shows the spinner at once and takes no second press until the file is ready, and the panel says what is being made when
 * that takes longer than a moment (a menu's choice has no button left to show it on). key names the file: asked for again
 * while it is on its way, from anywhere, it is not made twice. A failure is the caller's to show. */
export async function downloading<T>(key: string, make: () => Promise<T>, what: Made = 'download'): Promise<T | undefined> {
 if (going.has(key)) return undefined;
 going.add(key);
 const from = performance.now(), b = pressed && from - pressedAt < 400 ? pressed : null, go = b ? hold(b, 0) : still;
 if (b) taken.add(b);
 let hide = still;
 const slow = setTimeout(() => { hide = show(what); }, 200);
 // Shown for a moment even when the file is ready at once, so the press is seen to have worked.
 try { return await make(); } finally { clearTimeout(slow); hide(); going.delete(key); go(Math.max(60, 400 - (performance.now() - from))); }
}
// The server answers a download that names itself (?dl=) with a cookie of that name holding the reply's status (guard.rs), the only
// sign a page gets that the browser began to take a file. One that never comes stops the wait after a minute.
const begun = (name: string) => new Promise<void>((done, fail) => {
 const until = performance.now() + 60_000, key = `annexprime_dl_${name}=`;
 const look = () => {
  const got = document.cookie.split('; ').find(c => c.startsWith(key))?.slice(key.length);
  if (got) document.cookie = `${key}; Path=/; Max-Age=0`;
  if (got && +got >= 400) fail(new Error('The file could not be downloaded. Try again.'));
  else if (got || performance.now() > until) done();
  else setTimeout(look, 150);
 };
 look();
});
/** A PDF made with pdf.ts, which loads the first time one is asked for: to download, or to print (phones download it instead). */
export const withPDF = <T>(key: string, make: (pdf: typeof import('./pdf')) => Promise<T>) => downloading(key, async () => make(await import('./pdf')), 'PDF');

// ---------- a file that has arrived ----------
/** Says that a file is on this device, and in AnnexOne Desktop where: it keeps downloads in the computer's Downloads folder, and an
 * app that reports its downloads (desktop.downloads) says each one's whole path itself, which this then shows with a button that
 * opens the folder. A browser never tells a page where it puts a file. title: what to say in place of Downloaded; id: the message
 * this one takes the place of. */
export function saved(name: string, { title = 'Downloaded', path = '', id }: { title?: string; path?: string; id?: string | number } = {}) {
 if (desktop?.downloads && !path) { if (id !== undefined) toast.dismiss(id); return; }
 const show = path && desktop?.call ? { label: 'Show in folder', onClick: () => { desktop!.call!('reveal', { path }).catch(e => { toast.error((e as Error).message); }); } } : undefined;
 toast.success(title, { id, description: path || (desktop ? `${name || 'The file'} · in the Downloads folder` : name || undefined), action: show, duration: show ? 10_000 : undefined });
}
if (desktop?.downloads) addEventListener('annexone:download', e => {
 const { path = '', name = path.split(/[\\/]/).pop() ?? '', ok = true } = (e as CustomEvent<{ path?: string; name?: string; ok?: boolean }>).detail ?? {};
 if (ok) saved(name, { path: path || name }); else toast.error('The download did not finish', { description: name || undefined });
});
/** Saves what the page made itself (a list, contacts, a picture) as a file, and says so. data: the file, or its address. */
export function saveFile(data: Blob | string, name: string, title?: string) {
 const url = typeof data === 'string' ? data : URL.createObjectURL(data), a = Object.assign(document.createElement('a'), { href: url, download: name });
 a.dataset.take = '';
 document.body.append(a); a.click(); a.remove();
 if (typeof data !== 'string') setTimeout(() => URL.revokeObjectURL(url), 10_000);
 saved(name, { title });
}
/** Saves a PDF that was drawn here, and says so. */
export function savePDF(doc: { save(name: string): unknown }, name: string) { doc.save(name); saved(name); }

// Of a file of the server the browser says neither when it begins nor when it is whole. The server marks the first (begun) and
// tells the company's pages when the last of it is out (live.rs until_sent), which workspace.svelte.ts passes on to fileSent. A page
// that hears no such messages (the master console, a shared link) says that the download began.
const onTheWay = new Map<string, (whole: boolean) => void>();
let hears = false;
export const hearing = (on: boolean) => { hears = on; };
// Cut short: a phone's browser asks for the file again once the person agreed to it, so that is waited for before it is given up.
export function fileSent(id: string, whole: boolean) { if (whole) onTheWay.get(id)?.(true); else setTimeout(() => onTheWay.get(id)?.(false), 20_000); }
const after = (ms: number) => new Promise<undefined>(done => setTimeout(() => done(undefined), ms));
// Starts one file of the server through the browser itself, which shows its own progress and writes it to the disk as it comes.
// Resolves once it begins to arrive, with what tells when it is there.
async function start(url: string, name: string): Promise<{ end: Promise<boolean | undefined> }> {
 const at = new URL(url, location.href), id = Array.from(crypto.getRandomValues(new Uint8Array(8)), n => n.toString(16).padStart(2, '0')).join('');
 at.searchParams.set('dl', id);
 const whole = new Promise<boolean>(done => onTheWay.set(id, done)), end = Promise.race([whole, after(30 * 60_000)]).finally(() => onTheWay.delete(id));
 const a = Object.assign(document.createElement('a'), { href: at.href, download: name });
 a.dataset.take = '';
 document.body.append(a); a.click(); a.remove();
 try { await begun(id); } catch (e) { onTheWay.delete(id); throw e; }
 return { end };
}
/** Downloads a file of the server. The button waits until it starts to arrive; a refusal shows as a toast, and so does its end. name:
 * the file's, or what to call it where the server names it. */
export const takeFile = (url: string, name = '') => downloading(url, async () => {
 const { end } = await start(url, name);
 // The app says it itself, with the place, once it has the file.
 if (desktop?.downloads) return;
 if (!hears) { toast.success('Download started', { description: name || undefined }); return; }
 void (async () => {
  // A small file is there before anyone could read that it is on its way.
  let id: string | number | undefined, there = await Promise.race([end, after(1200)]);
  if (there === undefined) { id = toast.loading('Downloading', { description: name || undefined, duration: Infinity }); there = await end; }
  if (there) saved(name, { id }); else if (id !== undefined) toast.dismiss(id);
 })();
}).catch(e => { toast.error((e as Error).message); });
/** Several files of the server one after another, as browsers start them one by one, told of in one message. */
export async function takeFiles(files: { url: string; name: string }[]) {
 if (files.length === 1) return takeFile(files[0].url, files[0].name);
 const id = toast.loading(`Downloading ${files.length} files`, { duration: Infinity }), ends: Promise<boolean | undefined>[] = [];
 let failed = 0;
 for (const f of files) { try { ends.push((await start(f.url, f.name)).end); } catch { failed++; } await after(400); }
 if (failed) toast.error(failed === 1 ? '1 file could not be downloaded' : `${failed} files could not be downloaded`);
 if (!ends.length || desktop?.downloads) { toast.dismiss(id); return; }
 if (!hears) { toast.success('Downloads started', { id, duration: 4000 }); return; }
 void Promise.all(ends).then(all => { const n = all.filter(Boolean).length; if (n) saved(n === 1 ? '1 file' : `${n} files`, { id }); else toast.dismiss(id); });
}
