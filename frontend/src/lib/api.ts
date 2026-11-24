import type { Access, Company, ERPRecord, Firm, User, Workspace, PrintingDevice, PrintJobPayload, PrintLayout, DevicePortConfig, DeviceInput } from './types';
import { canRead, kinds, normalize } from './types';
let csrf = '';
// The firm this tab shows: a switch in another tab makes the API refuse this tab's calls (412), and it reloads.
let firm = '';
let signedOut = () => {};
// resume: the company the account was last working in, when the password signed in with does not open it: it asks for its own.
// access: what the account's plan opens (root console → Plans), and whether root suspended it.
export interface AuthResponse { user: User; company: Company; csrfToken: string; message?: string; root?: boolean; firms?: Firm[]; resume?: string; access?: Access | null }
// Every API reply carries a message for the person; data holds the record or rows.
export interface Reply<T = unknown> { message: string; data: T; total?: number; next?: string }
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
let versionTold = false;
function checkVersion(response: Response) {
 const server = response.headers.get('X-App-Version');
 if (versionTold || !server || server === appVersion || server === 'dev') return;
 versionTold = true;
 void import('svelte-sonner').then(({ toast }) => toast.info(`AnnexOne ${server} is on the server; this page is ${appVersion}.`, { duration: Infinity, action: { label: 'Reload', onClick: () => location.reload() } }));
}
export async function api<T = Reply>(path: string, method = 'GET', body?: unknown, proof?: string): Promise<T> {
 const form = body instanceof FormData;
 const response = await fetch(`/api${path}`, { method, credentials:'same-origin', headers: { 'X-Tab':tabId, ...(firm ? {'X-Firm':firm} : {}), ...(body !== undefined && !form ? {'Content-Type':'application/json'} : {}), ...(method !== 'GET' ? {'X-CSRF-Token':csrf} : {}), ...(proof ? {'X-Risk-Proof':proof} : {}) }, body: form ? body : body !== undefined ? JSON.stringify(body) : undefined })
  .catch(() => { throw new Error('No connection to the server. Check the network and try again.'); });
 checkVersion(response);
 const data = await response.json().catch(() => ({}));
 // The sign-in risk check asked for its quick check (428): solved here, the call goes once more with the answer.
 if (response.status === 428 && data.challenge && !proof) {
  const { solveProof } = await import('./proof');
  const nonce = await solveProof(String(data.challenge.salt), Number(data.challenge.bits));
  return api<T>(path, method, body, `${data.challenge.id}:${nonce}`);
 }
 if (!response.ok) {
  if (response.status === 401 && !path.startsWith('/auth/')) signedOut();
  if (response.status === 412) setTimeout(() => location.reload(), 1500);
  // A tab left open while the account signed in again holds an old security token: it reloads with the new one instead of
  // trying again, as every refused token counts against the device (block.go).
  if (response.status === 403 && data.error === 'Invalid security token') setTimeout(() => location.reload(), 1500);
  throw failure(response.status, data.error);
 }
 return data as T;
}
// Pages people outside the company open (links, customer care): no team session and no CSRF token. A failed call is theirs to explain, never a sign-out.
export async function pub<T = unknown>(path: string, method = 'GET', body?: unknown): Promise<Reply<T>> {
 const response = await fetch(`/api/public${path}`, { method, credentials:'same-origin', headers: body !== undefined ? {'Content-Type':'application/json'} : {}, body: body !== undefined ? JSON.stringify(body) : undefined });
 const data = await response.json().catch(() => ({}));
 if (!response.ok) throw Object.assign(new Error(data.error || 'This page is unavailable right now. Please try again in a moment.'), { status: response.status });
 return data;
}
// XMLHttpRequest because fetch cannot report how much has gone, and a video can take minutes to send.
export function sendFile<T = Reply>(path: string, form: FormData, progress: (percent: number) => void): Promise<T> {
 return new Promise((done, failed) => {
  const request = new XMLHttpRequest();
  request.open('POST', `/api${path}`);
  request.responseType = 'json';
  request.setRequestHeader('X-CSRF-Token', csrf);
  request.setRequestHeader('X-Tab', tabId);
  if (firm) request.setRequestHeader('X-Firm', firm);
  request.upload.onprogress = e => { if (e.lengthComputable && e.total > 0) progress(Math.round(e.loaded * 100 / e.total)); };
  request.onerror = () => failed(new Error('The connection dropped during the upload; try again.'));
  request.onload = () => {
   if (request.status >= 200 && request.status < 300) return done(request.response);
   if (request.status === 401) signedOut();
   if (request.status === 412) setTimeout(() => location.reload(), 1500);
   failed(failure(request.status, request.response?.error));
  };
  request.send(form);
 });
}
// sendPart PUTs one part of an upload (posts' uploads in parts) with its progress. A 409 answers where the server is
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
  request.upload.onprogress = e => progress(e.loaded);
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
export function setAuth(auth: AuthResponse) { csrf = auth.csrfToken; firm = auth.company.id; }
export async function loadWorkspace(role: string): Promise<Workspace & { company: Company; firms: Firm[] }> {
 // Every list API sends 15 rows unless asked for more (limit). Records come in pages of 500, each starting where the one before
 // ended (after/next): no page re-reads the records before it and none needs a count, so a long list loads in a few quick requests.
 const lists = await Promise.all(kinds.filter(kind => canRead(role, kind)).map(async kind => { const rows: ERPRecord[] = []; let after = ''; while (true) { const result = await api<Reply<ERPRecord[]>>(`/records/${kind}?limit=500&after=${encodeURIComponent(after)}`); rows.push(...result.data); if (!result.next || !result.data.length) break; after = result.next; } return rows; }));
 const admin = ['owner','admin'].includes(role);
 const [team, audit, me] = await Promise.all([admin ? api<Reply<User[]>>('/team?limit=200') : Promise.resolve({data:[]}), admin ? api<Reply<Workspace['audit']>>('/audit') : Promise.resolve({data:[]}), api<AuthResponse>('/auth/me')]);
 return { records:lists.flat().map(normalize), team:team.data, audit:audit.data, company:me.company, firms:me.firms ?? [] };
}
// Exact code or QR first, then the closest matches from the vector index (Qdrant), in any module or one.
export const searchRecords = async (q: string, kind?: string) => (await api<Reply<ERPRecord[]>>(`/search?q=${encodeURIComponent(q)}${kind ? `&kind=${kind}` : ''}`)).data.map(normalize);
// Photos are shrunk in the browser (longest side 1600 px, JPEG) so uploads stay small and quick.
export async function shrinkImage(file: File): Promise<Blob> {
 let bitmap: ImageBitmap;
 try { bitmap = await createImageBitmap(file); } catch { throw new Error(`${file.name} is not an image this browser can read. Use a JPEG, PNG or WebP photo.`); }
 const scale = Math.min(1, 1600 / Math.max(bitmap.width, bitmap.height));
 const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(bitmap.width * scale), height: Math.round(bitmap.height * scale) });
 const g = canvas.getContext('2d')!;
 // JPEG has no transparency: a transparent PNG (a signature) would otherwise turn black.
 g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height);
 g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
 bitmap.close();
 for (const quality of [0.85, 0.7, 0.5]) { const blob = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', quality)); if (blob && blob.size < 4_500_000) return blob; }
 throw new Error('This image is too detailed to upload. Try a smaller photo.');
}

// The small copy of a photo that lists and a shop's front show (about 480 px, under 512 KB), so a page of many photos
// loads quickly and spends little data; the full photo opens on the product's own page.
export async function thumbImage(file: Blob): Promise<Blob> {
 const bitmap = await createImageBitmap(file);
 const scale = Math.min(1, 480 / Math.max(bitmap.width, bitmap.height));
 const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(bitmap.width * scale), height: Math.round(bitmap.height * scale) });
 const g = canvas.getContext('2d')!;
 g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height);
 g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
 bitmap.close();
 for (const quality of [0.75, 0.55, 0.4]) { const blob = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', quality)); if (blob && blob.size < 500_000) return blob; }
 throw new Error('The small copy of this photo could not be made. Try a smaller photo.');
}

// AnnexOne Desktop Desktop App
export const getPrintingDevices = () => api<Reply<PrintingDevice[]>>('/printing/devices');
export const setDefaultPrintingDevice = (id: string, defaultPrinter?: string) => api<Reply>(`/printing/devices/${id}/default`, 'POST', { defaultPrinter });
export const deletePrintingDevice = (id: string) => api<Reply>(`/printing/devices/${id}`, 'DELETE');
export const submitPrintJob = (job: PrintJobPayload) => api<Reply<PrintJobPayload>>('/printing/jobs', 'POST', job);
// The built-in layouts and those AnnexOne Desktop made for the company (Settings → Printing picks one for a page).
export const getPrintLayouts = () => api<Reply<PrintLayout[]>>('/printing/layouts');

// Hardware Device & COM Port Input (Weighing Scale, Scanners)
export const controlDevicePort = (id: string, action: 'open' | 'close', config?: Partial<DevicePortConfig>) =>
  api<Reply<DevicePortConfig>>(`/printing/devices/${id}/port`, 'POST', { action, ...config });
export const sendDeviceInput = (input: Partial<DeviceInput>) => api<Reply<DeviceInput>>('/printing/input', 'POST', input);
export function listenDeviceInput(onInput: (data: DeviceInput) => void, onState?: (connected: boolean) => void) {
  const events = new EventSource('/api/printing/input/stream');
  events.onopen = () => onState?.(true);
  events.onerror = () => onState?.(false);
  events.addEventListener('device_input', (e: MessageEvent) => {
    try { onInput(JSON.parse(e.data)); } catch { /* ignore */ }
  });
  return () => events.close();
}
