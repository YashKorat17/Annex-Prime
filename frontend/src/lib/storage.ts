import { api, sendFile, sendPart, type Reply } from './api';
// Storage: the company's files and folders (backend general/storage.rs, shelf.rs). A file may carry details (a CAD design's code,
// category, weight, size X, Y and Z in micrometres, each optional, stones, pictures); what a person may do with each item comes with it.
export interface Stone { shape?: string; size?: string; pieces?: number; caratMilli?: number }
export interface Specs { code?: string; category?: string; notes?: string; weightMg?: number; xUm?: number; yUm?: number; zUm?: number; stones?: Stone[]; images?: string[] }
export type AccessLevel = 'see' | 'load' | 'once' | 'edit';
export interface Grant { user: string; level: AccessLevel; used?: string }
export interface StorageItem {
 id: string; parentId?: string; type: 'folder' | 'file'; name: string; mime?: string; size: number; hasThumb?: boolean; qualities?: string[]; shareToken?: string; shareOnce?: boolean;
 specs?: Specs; downloadedAt?: string; downloadedBy?: string; private?: boolean; access?: Grant[]; createdByName?: string; createdAt: string; updatedAt: string;
 canDownload?: boolean; oneTime?: boolean; canChange?: boolean;
}
export interface StorageList { items: StorageItem[]; breadcrumbs: StorageItem[]; usedBytes: number; limitBytes: number; unlimited: boolean; categories: { name: string; count: number }[]; waiting: number; canAdd: boolean; canManage: boolean }
export const levels: [AccessLevel, string][] = [['see', 'See only'], ['load', 'See and download'], ['once', 'Download once'], ['edit', 'Upload and change']];
export const stonesText = (s?: Specs) => (s?.stones ?? []).map(r => [r.shape, r.size, `× ${r.pieces ?? 0}`, r.caratMilli ? `(${r.caratMilli / 1000} ct)` : ''].filter(Boolean).join(' '));
// A design's size in mm: the X, Y and Z that were given ("X 12.5 × Z 3.2 mm"), else ''.
export const sizeText = (s?: Specs) => { const given = ([['X', s?.xUm], ['Y', s?.yUm], ['Z', s?.zUm]] as const).filter(([, v]) => v).map(([k, v]) => `${k} ${+((v ?? 0) / 1000).toFixed(3)}`); return given.length ? `${given.join(' × ')} mm` : ''; };
export const stonesTotal = (s?: Specs) => { const pcs = (s?.stones ?? []).reduce((n, r) => n + (r.pieces ?? 0), 0), ct = (s?.stones ?? []).reduce((n, r) => n + (r.caratMilli ?? 0), 0); return pcs ? `${pcs} ${pcs === 1 ? 'stone' : 'stones'}${ct ? ` · ${ct / 1000} ct` : ''}` : ''; };
// A file's address. Shown in the page it carries the file's version, so the browser keeps what it got until the file changes.
export function fileUrl(item: StorageItem, o: { inline?: boolean; quality?: string; chunk?: number } = {}) {
 const p = new URLSearchParams();
 if (o.inline) { p.set('inline', '1'); p.set('v', String(new Date(item.updatedAt).getTime())); }
 if (o.quality && o.quality !== 'original') p.set('quality', o.quality);
 if (o.chunk) p.set('chunk', String(o.chunk));
 return `/api/storage/${item.id}/file${p.size ? `?${p}` : ''}`;
}
// A download goes through the browser itself: it starts at once, shows its own progress and writes to the disk as it comes. (Read
// into the page first, as before v1.74, a large file waited whole in memory before it was saved.)
export function download(item: StorageItem) {
 const a = document.createElement('a');
 a.href = fileUrl(item); a.download = item.name;
 document.body.append(a); a.click(); a.remove();
}

// ----- uploads -----
// Parts and small files go up several at once: on a fast line what takes time is waiting for the server's answer to each, so one
// after another most of the line stood idle.
const lanes = 4, partBytes = 8 << 20, tries = 5;
let busy = 0;
const waiting: (() => void)[] = [];
async function lane<T>(run: () => Promise<T>): Promise<T> {
 if (busy >= lanes) await new Promise<void>(go => waiting.push(go));
 busy++;
 try { return await run(); } finally { busy--; waiting.shift()?.(); }
}
const pause = (ms: number) => new Promise(done => setTimeout(done, ms));
const failedStatus = (e: unknown) => (e as { status?: number }).status ?? 0;
// A dropped connection, a busy server or a slow one is worth another try; a refusal is not.
const again = (e: unknown) => { const s = failedStatus(e); return !s || s >= 500 || s === 408 || s === 429; };
/** Uploads one file; progress hears the bytes gone so far. replace is the file it takes the place of. */
export async function uploadFile(file: File, to: { parentId?: string; replace?: string }, progress: (loaded: number) => void): Promise<StorageItem> {
 const thumb = file.type.startsWith('image/') ? await smallCopy(file) : null;
 const form = new FormData();
 if (thumb) form.append('thumb', thumb, 'thumb.jpg');
 if (file.size <= partBytes && !to.replace) {
  form.append('parentId', to.parentId ?? '');
  form.append('file', file);
  return (await lane(() => sendFile<Reply<StorageItem>>('/storage/files', form, p => progress(Math.round(file.size * p / 100))))).data;
 }
 const { id, chunk } = (await api<Reply<{ id: string; chunk: number }>>('/storage/uploads', 'POST', { name: file.name, size: file.size, mime: file.type, parentId: to.parentId ?? '', replace: to.replace ?? '' })).data;
 const gone = new Map<number, number>();
 const told = (at: number, n: number) => { gone.set(at, n); progress([...gone.values()].reduce((a, b) => a + b, 0)); };
 let stopped = false;
 const part = (at: number) => lane(async () => {
  const blob = file.slice(at, Math.min(file.size, at + chunk));
  for (let n = 1; !stopped; n++) {
   try { await sendPart(`/storage/uploads/${id}?offset=${at}`, blob, loaded => told(at, Math.min(loaded, blob.size))); told(at, blob.size); return; }
   catch (e) { told(at, 0); if (n >= tries || !again(e)) { stopped = true; throw e; } await pause(500 * 2 ** n); }
  }
 });
 try {
  let left = Array.from({ length: Math.ceil(file.size / chunk) }, (_, i) => i * chunk);
  for (let n = 1; ; n++) {
   await Promise.all(left.map(part));
   try { return (await sendFile<Reply<StorageItem>>(`/storage/uploads/${id}/finish`, form, () => {})).data; }
   catch (e) {
    // The server names the parts it does not have (it started again meanwhile): those go up once more.
    const missing = (e as { missing?: number[] }).missing;
    if (n >= 3 || !missing?.length) throw e;
    left = missing;
   }
  }
 } catch (e) { void api(`/storage/uploads/${id}`, 'DELETE').catch(() => {}); throw e; }
}
// A small copy of a picture, shown in lists instead of the whole one.
async function smallCopy(file: File): Promise<Blob | null> {
 try {
  const bmp = await createImageBitmap(file, { imageOrientation: 'from-image' });
  try {
   const scale = Math.min(1, 480 / Math.max(bmp.width, bmp.height));
   const canvas = document.createElement('canvas');
   canvas.width = Math.max(1, Math.round(bmp.width * scale)); canvas.height = Math.max(1, Math.round(bmp.height * scale));
   const g = canvas.getContext('2d');
   if (!g) return null;
   g.imageSmoothingQuality = 'high';
   g.drawImage(bmp, 0, 0, canvas.width, canvas.height);
   for (const q of [0.68, 0.5, 0.35]) {
    const b = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', q));
    if (b && b.size < 400_000) return b;
   }
  } finally { bmp.close(); }
 } catch { /* a picture this browser does not read goes up without one */ }
 return null;
}
