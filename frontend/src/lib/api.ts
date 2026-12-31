import type { Access, ApiLabel, Company, ERPRecord, Firm, Kind, User, PrintingDevice, PrintJobPayload, PrintLayout, DevicePortConfig, DeviceInput } from './types';
import { canRead, kinds, normalize } from './types';
import { onButton } from './waiting.svelte';
import { homeMetalKey, sessionHintKey, takeEarly } from './early';
import { used } from './idle';
let csrf = '';
// The firm this tab shows: a switch in another tab makes the API refuse this tab's calls (412), and it reloads.
let firm = '';
let signedOut = () => {};
// resume: the company the account was last working in, when the password signed in with does not open it: it asks for its own.
// access: what the account's plan opens (root console → Plans), and whether root suspended it.
export interface AuthResponse { user: User; company: Company; csrfToken: string; message?: string; root?: boolean; firms?: Firm[]; resume?: string; access?: Access | null }
export interface AffectedInvoice { id: string; kind: 'invoices' | 'retail'; code: string; type: string; date: string; customerName?: string; productName: string; fromTouchBps: number; toTouchBps: number }
// Every API reply carries a message for the person; data holds the record or rows.
export interface Reply<T = unknown> { message: string; data: T; total?: number; next?: string; affectedInvoices?: AffectedInvoice[] }
// A 401 from anything but the sign-in calls means the session ended: back to the sign-in page.
export const onSignedOut = (fn: () => void) => { signedOut = fn; };
export const sessionEnded = () => signedOut();
// This tab's changes come back to it as live updates too (/api/live); the API names the tab so it can skip them.
export const tabId = Math.random().toString(36).slice(2);
// What went wrong in a few words, when the API's own reply says nothing (a proxy page, a dropped connection).
const statusWords: Record<number, string> = { 400: 'The request was not valid', 402: 'Your plan does not include this', 403: 'Your role does not allow this', 404: 'Not found; it may have been deleted', 409: 'Already exists or changed meanwhile; reload and try again', 413: 'Too large to send', 428: 'The safety check was not passed; try again', 429: 'Too many requests; wait a minute' };
// The status rides along, so a page can answer one (423: an account in its lock-in before deletion).
const failure = (status: number, error?: string) => Object.assign(new Error(error || (status >= 500 || status === 0 ? 'The server is not responding. Start the API and database, then try again.' : statusWords[status] ?? `Request failed (${status})`)), { status });
// The app's version (VERSION at the project's root). The API sends its own with every reply (X-App-Version): a newer
// one than this page was built with offers a reload, once a page.
export const appVersion = __APP_VERSION__;
// The message leaves after half a minute, and comes back an hour later while the page is still the old one.
let versionTold = 0;
function checkVersion(response: Response) {
 const server = response.headers.get('X-App-Version');
 if (Date.now() - versionTold < 3_600_000 || !server || server === appVersion || server === 'dev') return;
 versionTold = Date.now();
 void import('$lib/toast').then(({ toast }) => toast.info(`AnnexOne ${server} is on the server; this page is ${appVersion}.`, { id: 'app-version', duration: 30000, action: { label: 'Reload', onClick: () => location.reload() } }));
}
// A busy server answers a read 503 with Retry-After (admission, the API's guard.rs): it comes back a moment later, up to six
// times, each wait longer and spread at random so that many tabs do not all return at once.
const busyTries = 6;
// Changes to the books carry a key of their own (Idempotency-Key, the API's once.rs), so one that is sent again is made
// once. A change whose answer never came goes again by itself, up to three times in all; when that fails too, its key is
// kept a while: pressing Save again sends the same change under the same key, and a bill that was saved after all is not
// saved twice. A change sent twice on purpose (the first was answered) has a key each time. Not for a bill's email, which
// carries a file: once.rs leaves it out.
const keyed = /^\/(records|settlements|melting|touch|labels|contacts|planner|reminders|aes|ai|brochures|dies)(?=[/?]|$)(?!.*\/email$)/;
const changeTries = 3, keepKey = 10 * 60_000;
const unanswered = new Map<string, { key: string; until: number }>();
const newKey = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('');
// Nobody knows yet whether the change was made: no answer, a server that is away or busy, or one still at it.
const noAnswer = (r: Response | null) => !r || r.status === 502 || r.status === 503 || r.status === 504 || (r.status === 409 && r.headers.has('Retry-After'));
// The button that was pressed for a call shows it is waiting until the reply is here (waiting.svelte.ts).
export async function api<T = Reply>(path: string, method = 'GET', body?: unknown): Promise<T> { const done = onButton(method); try { return await call<T>(path, method, body); } finally { done(); } }
// keepSession tells the server the person is still working (idle.ts), without the button pressed last showing a wait.
export async function keepSession() { try { await call<Reply>('/auth/keep', 'POST'); } catch (e) { if ((e as { status?: number }).status === 401) signedOut(); throw e; } }
// keepalive: a page that closes still gets its goodbye to the scanner's other side sent.
async function call<T>(path: string, method: string, body?: unknown, proof?: string, tries = 0): Promise<T> {
 const form = body instanceof FormData;
 const sent = body !== undefined && !form ? JSON.stringify(body) : undefined;
 const change = method !== 'GET' && !form && keyed.test(path) ? `${firm} ${method} ${path} ${sent ?? ''}` : '';
 const kept = change ? unanswered.get(change) : undefined;
 // Taken out while it is on its way: the same change sent beside it is another one.
 if (kept) unanswered.delete(change);
 const again = !!kept && kept.until > Date.now(), key = again ? kept.key : change ? newKey() : '';
 const send = () => fetch(`/api${path}`, { method, credentials:'same-origin', keepalive: path.startsWith('/scan/'), headers: { 'X-Tab':tabId, ...(firm ? {'X-Firm':firm} : {}), ...(body !== undefined && !form ? {'Content-Type':'application/json'} : {}), ...(method !== 'GET' ? {'X-CSRF-Token':csrf} : {}), ...(proof ? {'X-Risk-Proof':proof} : {}), ...(key ? {'Idempotency-Key':key} : {}) }, body: form ? body : sent });
 // The first reads were asked for before this code was here (early.ts); one that failed is asked for again.
 const first = method === 'GET' && !tries ? takeEarly(path) : undefined;
 let answer = await (first ? first.catch(send) : send()).catch(() => null);
 for (let n = 1; key && n < changeTries && noAnswer(answer) && navigator.onLine; n++) {
  void answer?.body?.cancel().catch(() => {});
  await new Promise(done => setTimeout(done, 1500 * n * (0.7 + Math.random() * 0.6)));
  answer = await send().catch(() => null);
 }
 if (key && noAnswer(answer)) {
  for (const [k, v] of unanswered) if (v.until <= Date.now()) unanswered.delete(k);
  unanswered.set(change, { key, until: Date.now() + keepKey });
 }
 const response = answer;
 if (!response) throw new Error('No connection to the server. Check the network and try again.');
 checkVersion(response);
 if (response.status === 503 && method === 'GET' && tries < busyTries && response.headers.get('Retry-After')) {
  void response.body?.cancel().catch(() => {});
  const wait = Number(response.headers.get('Retry-After')) * 1000 * (tries + 1) * (0.5 + Math.random());
  await new Promise(done => setTimeout(done, wait));
  return call<T>(path, method, body, proof, tries + 1);
 }
 const data = await response.json().catch(() => ({}));
 // The sign-in risk check asked for its quick check (428): solved here, the call goes once more with the answer.
 if (response.status === 428 && data.challenge && !proof) {
  const { solveProof } = await import('./proof');
  const nonce = await solveProof(String(data.challenge.salt), Number(data.challenge.bits));
  return call<T>(path, method, body, `${data.challenge.id}:${nonce}`);
 }
 if (!response.ok) {
  if (response.status === 401 && !path.startsWith('/auth/')) signedOut();
  if (response.status === 412) setTimeout(() => location.reload(), 1500);
  // A tab left open while the account signed in again holds an old security token: it reloads with the new one instead of
  // trying again, as every refused token counts against the device (block.rs).
  if (response.status === 403 && data.error === 'Invalid security token') setTimeout(() => location.reload(), 1500);
  // A refused purchase touch change names the bills already holding its stock (affectedInvoices), for the page's list.
  throw Object.assign(failure(response.status, data.error), data.affectedInvoices ? { affectedInvoices: data.affectedInvoices as AffectedInvoice[] } : {});
 }
 // Pressed again after no answer came, and the first one had been saved: said so, as nothing was added this time.
 if (again && response.headers.has('Idempotency-Replayed') && typeof data.message === 'string') data.message = `${data.message} (saved the first time; nothing was added twice)`;
 return data as T;
}
// Pages people outside the company open (links, customer care): no team session and no CSRF token. A failed call is theirs to explain, never a sign-out.
export async function pub<T = unknown>(path: string, method = 'GET', body?: unknown): Promise<Reply<T>> { const done = onButton(method); try { return await pubCall<T>(path, method, body); } finally { done(); } }
async function pubCall<T>(path: string, method: string, body?: unknown): Promise<Reply<T>> {
 const response = await fetch(`/api/public${path}`, { method, credentials:'same-origin', headers: body !== undefined ? {'Content-Type':'application/json'} : {}, body: body !== undefined ? JSON.stringify(body) : undefined });
 const data = await response.json().catch(() => ({}));
 if (!response.ok) throw Object.assign(new Error(data.error || 'This page is unavailable right now. Please try again in a moment.'), { status: response.status });
 return data;
}
// XMLHttpRequest because fetch cannot report how much has gone, and a video can take minutes to send.
export function sendFile<T = Reply>(path: string, form: FormData, progress: (percent: number) => void, method = 'POST'): Promise<T> {
 const ended = onButton(method);
 return new Promise<T>((done, failed) => {
  const request = new XMLHttpRequest();
  request.open(method, `/api${path}`);
  request.responseType = 'json';
  request.setRequestHeader('X-CSRF-Token', csrf);
  request.setRequestHeader('X-Tab', tabId);
  if (firm) request.setRequestHeader('X-Firm', firm);
  // A long upload is work too: nobody is signed out while a file is on its way.
  request.upload.onprogress = e => { used(); if (e.lengthComputable && e.total > 0) progress(Math.round(e.loaded * 100 / e.total)); };
  request.onerror = () => failed(new Error('The connection dropped during the upload; try again.'));
  request.onload = () => {
   if (request.status >= 200 && request.status < 300) return done(request.response);
   if (request.status === 401) signedOut();
   if (request.status === 412) setTimeout(() => location.reload(), 1500);
   // An upload in parts the server did not get whole names what is missing (storage.ts sends it again).
   failed(Object.assign(failure(request.status, request.response?.error), request.response?.missing ? { missing: request.response.missing as number[] } : {}));
  };
  request.send(form);
 }).finally(ended);
}
// sendPart PUTs one part of an upload (Storage's uploads in parts) with its progress. A 409 answers where the server is
// (received), so the caller goes on from there; anything else not 2xx fails.
export function sendPart(path: string, part: Blob, progress: (loaded: number) => void): Promise<{ status: number; received: number }> {
 return new Promise((done, failed) => {
  const request = new XMLHttpRequest();
  request.open('PUT', `/api${path}`);
  request.responseType = 'json';
  request.setRequestHeader('X-CSRF-Token', csrf);
  request.setRequestHeader('X-Tab', tabId);
  request.setRequestHeader('Content-Type', 'application/octet-stream');
  if (firm) request.setRequestHeader('X-Firm', firm);
  request.upload.onprogress = e => { used(); progress(e.loaded); };
  request.onerror = () => failed(new Error('The connection dropped during the upload'));
  request.ontimeout = () => failed(new Error('The upload timed out'));
  request.onload = () => {
   const r = request.response ?? {};
   if (request.status >= 200 && request.status < 300) return done({ status: request.status, received: Number(r.data?.received ?? 0) });
   if (request.status === 409) return done({ status: 409, received: Number(r.received ?? 0) });
   if (request.status === 401) signedOut();
   failed(failure(request.status, r.error));
  };
  request.send(part);
 });
}
export const hasSessionHint = () => { try { return localStorage.getItem(sessionHintKey) === '1'; } catch { return false; } };
export const clearSessionHint = () => { try { localStorage.removeItem(sessionHintKey); localStorage.removeItem(homeMetalKey); } catch { /* no storage */ } };
export function setAuth(auth: AuthResponse) { csrf = auth.csrfToken; firm = auth.company.id; try { localStorage.setItem(sessionHintKey, '1'); } catch { /* no storage */ } }
// cursors: where each list's next delta starts (the API's cursor of its last load), by kind.
export type ListCursors = Partial<Record<Kind, number>>;
type ListReply = Reply<ERPRecord[]> & { cursor?: number; gone?: string[]; full?: boolean };
// The company comes with every load (a payment moves its metal stock), alongside the lists, not after them: from far away (India
// to a server in Europe) each wait in turn is a round trip. The team does not, nor the activity log: only their own pages read
// them (store.loadTeam, ActivityLog).
const extras = (known?: { company: Company; firms: Firm[] }) => known ? Promise.resolve(known as AuthResponse) : api<AuthResponse>('/auth/me');
// One list whole, for a page that works from it in memory: pages of 2000, each starting where the one before ended
// (after/next), so no page re-reads the records before it and none needs a count.
async function loadList(kind: Kind) { const rows: ERPRecord[] = []; let after = '', cursor = 0; while (true) { const result = await api<ListReply>(`/records/${kind}?limit=2000&after=${encodeURIComponent(after)}`); cursor ||= result.cursor ?? 0; rows.push(...result.data); if (!result.next || !result.data.length) break; after = result.next; } return { kind, rows, cursor }; }
// The lists of `which` (those a page asked for: store.need) and the company. A list no page has asked
// for is not loaded at all: the list pages and the overview ask the server for one page at a time (/page, /overview).
export async function loadWorkspace(role: string, known: { company: Company; firms: Firm[] } | undefined, which: Kind[]): Promise<{ records: ERPRecord[]; company: Company; firms: Firm[]; cursors: ListCursors }> {
 const [lists, me] = await Promise.all([Promise.all(which.filter(kind => canRead(role, kind)).map(loadList)), extras(known)]);
 const cursors: ListCursors = {};
 for (const l of lists) cursors[l.kind] = l.cursor || Date.now() - 30000;
 return { records:lists.flatMap(l => l.rows).map(normalize), company:me.company, firms:me.firms ?? [], cursors };
}
// Lists a page asks for after sign-in (store.need), each whole, with where its next delta starts.
export async function loadKinds(role: string, which: Kind[]): Promise<{ records: ERPRecord[]; cursors: ListCursors }> {
 const lists = await Promise.all(which.filter(kind => canRead(role, kind)).map(loadList));
 const cursors: ListCursors = {};
 for (const l of lists) cursors[l.kind] = l.cursor || Date.now() - 30000;
 return { records: lists.flatMap(l => l.rows).map(normalize), cursors };
}
const changedSince = (kind: Kind, cursor: number) => api<ListReply>(`/records/${kind}?since=${cursor}`);
// loadChanges asks each list only for what changed since its last load (?since=): the records saved since, and the IDs of those
// deleted or settled since (gone). null when a list must load whole (no cursor yet, or more changed than a delta holds).
export async function loadChanges(role: string, cursors: ListCursors): Promise<{ company: Company; firms: Firm[]; cursors: ListCursors; changed: ERPRecord[]; gone: string[] } | null> {
 // Only the lists in memory (those with a cursor) catch up; one never loaded stays unloaded.
 const readable = kinds.filter(kind => canRead(role, kind) && cursors[kind]);
 const [lists, me] = await Promise.all([Promise.all(readable.map(async kind => ({ kind, reply: await changedSince(kind, cursors[kind]!) }))), extras()]);
 if (lists.some(l => l.reply.full || !l.reply.cursor)) return null;
 const next: ListCursors = {};
 for (const l of lists) next[l.kind] = l.reply.cursor;
 return { changed:lists.flatMap(l => l.reply.data).map(normalize), gone:lists.flatMap(l => l.reply.gone ?? []), company:me.company, firms:me.firms ?? [], cursors:next };
}
// The same for lists read by parts (billlists.svelte.ts), which have no whole load to give them a cursor: listCursor is where the changes
// of now start, and listChanges what was saved in one list since, whole, with the IDs of what is gone. full: more than one answer holds.
export const listCursor = async (kind: Kind) => (await api<ListReply>(`/records/${kind}?limit=1&after=`)).cursor ?? 0;
export const listChanges = async (kind: Kind, since: number) => { const r = await changedSince(kind, since); return { kind, rows: r.data.map(normalize), gone: r.gone ?? [], full: !!r.full || !r.cursor, cursor: r.cursor ?? since }; };
// Exact code or QR first, then the closest matches from the vector index (Qdrant), in any module or one. limit: how many at most, up to
// 60; the server's own 15 unless said.
export const searchRecords = async (q: string, kind?: string, limit = 0) => (await api<Reply<ERPRecord[]>>(`/search?q=${encodeURIComponent(q)}${kind ? `&kind=${kind}` : ''}${limit ? `&limit=${limit}` : ''}`)).data.map(normalize);
// The whole rows of a few records by ID, for a form that searches the server rather than holding the kind's whole list and
// still needs some records whole (the products on a bill it is editing). Live records only, in the order asked, up to 500.
export const recordsByIds = async (kind: string, ids: string[]) => ids.length ? (await api<Reply<ERPRecord[]>>(`/records/${kind}/by-ids?ids=${ids.map(encodeURIComponent).join(',')}`)).data.map(normalize) : [];
// How many live records a list has, of every metal: a page loads a short list whole and searches a long one (billlists.svelte.ts).
export const listSize = async (kind: string) => (await api<Reply<ERPRecord[]>>(`/records/${kind}?page=1&limit=1`)).total ?? 0;
// The next hundred of a list in the order it loads whole, newest first, each record whole: what a picker shows of a long list before
// anything is typed.
export const listNext = async (kind: Kind, after: string) => { const r = await api<ListReply>(`/records/${kind}?limit=100&after=${encodeURIComponent(after)}`); return { rows: r.data.map(normalize), next: r.next ?? '' }; };
// One page of a list as the list's own page asks for it: every match of a metal, closest first, as cut rows (part), and how many match.
export const listPage = async (kind: string, ask: Record<string, string>) => { const r = await api<Reply<ERPRecord[]>>(`/page/${kind}?${new URLSearchParams(ask)}`); return { rows: r.data.map(normalize), total: r.total ?? 0 }; };
// The lean rack list for a bill form: each rack's name, box flag and totals, but not its per-placement stock lines.
export const racksLean = async (): Promise<ERPRecord[]> => (await api<Reply<ERPRecord[]>>(`/records/racks/lean`)).data.map(normalize);
// A product whole, with the racks that hold it: its page's answer names them beside it, each cut to its lines of that product.
export const productStock = async (id: string) => { const { record, beside } = (await api<{ data: { record: ERPRecord; beside: ERPRecord[] } }>(`/related/products/${encodeURIComponent(id)}`)).data; return { product: normalize(record), racks: beside.filter(r => r.kind === 'racks').map(normalize) }; };
// A rack with everything on it.
export const rackWhole = async (id: string) => normalize((await api<{ data: { record: ERPRecord } }>(`/related/racks/${encodeURIComponent(id)}`)).data.record);
// Photos are made ready in the browser before they go up, so uploads stay small and quick on a shop's mobile data: the
// file is decoded once, turned upright by its camera tag, and drawn at most 1600 px on its longest side, on white: a
// transparent PNG signature would otherwise turn black. A photo goes up as WebP, about a quarter smaller than JPEG at
// the same look, from the browsers that can write it (Safari cannot: it sends JPEG); signatures and logos stay JPEG.
// Where a small copy is asked for (lists and a shop's front show it, about 480 px, under 512 KB), it is drawn from that
// same decode, not from the compressed photo, so it is sharper and costs no second decode; both are encoded side by
// side. Re-encoding also drops the camera's tags (a phone's GPS position), which a product photo on a public shop page
// must not carry.
async function encode(bitmap: ImageBitmap, side: number, qualities: number[], limit: number, type = 'image/jpeg'): Promise<Blob | null> {
 const scale = Math.min(1, side / Math.max(bitmap.width, bitmap.height));
 const w = Math.max(1, Math.round(bitmap.width * scale)), h = Math.max(1, Math.round(bitmap.height * scale));
 // OffscreenCanvas encodes off the page's thread where the browser has it; an older one uses a canvas element.
 const off = typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(w, h) : null;
 const canvas = off ?? Object.assign(document.createElement('canvas'), { width: w, height: h });
 const g = canvas.getContext('2d') as CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;
 g.fillStyle = '#fff'; g.fillRect(0, 0, w, h);
 g.imageSmoothingEnabled = true; g.imageSmoothingQuality = 'high';
 g.drawImage(bitmap, 0, 0, w, h);
 for (const quality of qualities) {
  let blob = off ? await off.convertToBlob({ type, quality }) : await new Promise<Blob | null>(done => (canvas as HTMLCanvasElement).toBlob(done, type, quality));
  // A browser that cannot write WebP answers with a PNG, many times the size.
  if (blob && blob.type !== type) { type = 'image/jpeg'; blob = off ? await off.convertToBlob({ type, quality }) : await new Promise<Blob | null>(done => (canvas as HTMLCanvasElement).toBlob(done, type, quality)); }
  if (blob && blob.size < limit) return blob;
 }
 return null;
}
export async function prepareImage(file: Blob, withThumb = false, type = 'image/jpeg'): Promise<{ full: Blob; thumb?: Blob }> {
 const name = file instanceof File ? file.name : 'This file';
 let bitmap: ImageBitmap;
 try { bitmap = await createImageBitmap(file, { imageOrientation: 'from-image' }); } catch { throw new Error(`${name} is not an image this browser can read. Use a JPEG, PNG or WebP photo.`); }
 try {
  const [full, thumb] = await Promise.all([encode(bitmap, 1600, [0.82, 0.7, 0.5], 4_500_000, type), withThumb ? encode(bitmap, 480, [0.72, 0.55, 0.4], 500_000, type) : Promise.resolve(undefined)]);
  if (!full) throw new Error('This image is too detailed to upload. Try a smaller photo.');
  if (withThumb && !thumb) throw new Error('The small copy of this photo could not be made. Try a smaller photo.');
  return { full, thumb: thumb ?? undefined };
 } finally { bitmap.close(); }
}

// AnnexOne Desktop Desktop App
export const getPrintingDevices = () => api<Reply<PrintingDevice[]>>('/printing/devices');
export const setDefaultPrintingDevice = (id: string, defaultPrinter?: string) => api<Reply>(`/printing/devices/${id}/default`, 'POST', { defaultPrinter });
export const deletePrintingDevice = (id: string) => api<Reply>(`/printing/devices/${id}`, 'DELETE');
export const submitPrintJob = (job: PrintJobPayload) => api<Reply<PrintJobPayload>>('/printing/jobs', 'POST', job);
// The built-in layouts and those AnnexOne Desktop made for the company (Settings → Printing picks one for a page).
export const getApiLabels = () => api<Reply<ApiLabel[]>>('/printing/labels');
export const getPrintLayouts = () => api<Reply<PrintLayout[]>>('/printing/layouts');

// MCX Silver and Gold live quotes of the default contract (mcx.rs). Prices are rupees a kilogram for both metals (priceUnit
// "KG"); quoteUnit is the unit MCX itself quotes in (Gold "10 g", Silver "1 kg"). The contracts' expiry dates are the same for
// every company, and only root reads and changes them, on the master console (root.ts).
export interface MCXQuote { symbol: string; expiry: string; lastPrice: string; change: string; perChange: string; prevClose: string; priceUnit: string; quoteUnit: string; lastupdTime: string; open?: string; high?: string; low?: string }
export interface MCXPrices { silver: MCXQuote; gold: MCXQuote; fetchedAt: string }
// source: auto (fetched from Moneycontrol) or root (added by root); default: the contract every company's price follows.
export interface MCXExpiryItem { commodity: string; expiryDate: string; fetchedAt: string; source: 'auto' | 'root'; default?: boolean }
export const getMCXPrices = () => api<Reply<MCXPrices>>('/mcx/prices');

// Hardware Device & COM Port Input (Weighing Scale, Scanners)
export const controlDevicePort = (id: string, action: 'open' | 'close', config?: Partial<DevicePortConfig>) =>
  api<Reply<DevicePortConfig>>(`/printing/devices/${id}/port`, 'POST', { action, ...config });
export function listenDeviceInput(onInput: (data: DeviceInput) => void, onState?: (connected: boolean) => void) {
  const events = new EventSource('/api/printing/input/stream');
  events.onopen = () => onState?.(true);
  events.onerror = () => onState?.(false);
  events.addEventListener('device_input', (e: MessageEvent) => {
    try { onInput(JSON.parse(e.data)); } catch { /* ignore */ }
  });
  return () => events.close();
}
