import { api, sendFile, sendPart, type Reply } from './api';
import { imageSrc } from './types';
import { takeFile, takeFiles } from './waiting.svelte';
// Storage: the company's files and folders (backend general/storage.rs, shelf.rs). A file may carry details (a CAD design's code,
// category, weight, size X, Y and Z in micrometres, each optional, stones, pictures); what a person may do with each item comes with it.
export interface Stone { shape?: string; size?: string; pieces?: number; caratMilli?: number }
export interface Specs { code?: string; category?: string; notes?: string; weightMg?: number; xUm?: number; yUm?: number; zUm?: number; stones?: Stone[]; images?: string[] }
export type AccessLevel = 'see' | 'load' | 'once' | 'edit';
// until: when what a person was given ends; after it the item is closed to them.
export interface Grant { user: string; level: AccessLevel; used?: string; until?: string }
// A link of its own to a file or folder: for a time (until), for one download (once), both or neither.
export interface ShareLink { token: string; until?: string; once?: boolean; by: string; at: string }
export interface StorageItem {
 id: string; parentId?: string; type: 'folder' | 'file'; name: string; mime?: string; size: number; hasThumb?: boolean; qualities?: string[]; shareToken?: string; shareOnce?: boolean; links?: ShareLink[];
 /** The folder the CAD Designer page keeps its designs in. */
 cad?: boolean;
 specs?: Specs; downloadedAt?: string; downloadedBy?: string; private?: boolean; access?: Grant[]; createdByName?: string; createdAt: string; updatedAt: string;
 canDownload?: boolean; oneTime?: boolean; canChange?: boolean;
}
/** pricePaise: what a gram of the category costs, for who works on the designs (CadCategories.svelte). */
export interface Counted { name: string; count: number; pricePaise?: number }
/** The CAD Designer page (GET /storage/cad): its folder ('' when only some folders in it are the person's), its categories, and what they may do. */
export interface CadHome { folderId: string; designs: number; categories: Counted[]; canEdit: boolean; canManage: boolean; canTeam: boolean }
export interface StorageList { items: StorageItem[]; breadcrumbs: StorageItem[]; usedBytes: number; limitBytes: number; unlimited: boolean; /** The figures are this person's own: the Team page gave them an upload limit. */ ownLimit?: boolean; categories: Counted[]; waiting: number; canAdd: boolean; canManage: boolean }
// How long a link or a person's access lasts, in minutes; 0 has no end.
export const spans: [number, string][] = [[5, '5 minutes'], [15, '15 minutes'], [60, '1 hour'], [1440, '1 day'], [10080, '7 days'], [43200, '30 days'], [0, 'No end']];
export const ended = (until?: string) => !!until && new Date(until).getTime() <= Date.now();
export const shareUrl = (token: string) => `${location.origin}/share/${token}`;
/** What shows on an item: how many links to it work now. */
export const openLinks = (it: StorageItem) => (it.shareToken ? 1 : 0) + (it.links ?? []).filter(l => !ended(l.until)).length;
export const levels: [AccessLevel, string][] = [['see', 'See only'], ['load', 'See and download'], ['once', 'Download once'], ['edit', 'Upload and change']];
/** What a file is, by the end of its name ("STL"), and '' for a folder or a name without one. */
export const fileType = (it: StorageItem) => it.type === 'file' ? /[^.]\.([a-z0-9]{1,6})$/i.exec(it.name)?.[1].toUpperCase() ?? '' : '';
/** Its name as the lists show it, without that end: the type stands beside it. */
export const shortName = (it: StorageItem) => { const t = fileType(it); return t ? it.name.slice(0, -t.length - 1) : it.name; };
/** The small picture of a file: a design's main one, or a photo's own copy where the person may have the photo. '' without one. */
export const tilePicture = (it: StorageItem) => it.specs?.images?.length ? imageSrc(it.specs.images[0], true)
 : it.mime?.startsWith('image/') && it.hasThumb && it.canDownload && !it.oneTime ? fileUrl(it, { inline: true, quality: 'low' }) : '';
// A design's size in mm: the X, Y and Z that were given ("X 12.5 × Z 3.2 mm"), else ''.
export const sizeText = (s?: Specs) => { const given = ([['X', s?.xUm], ['Y', s?.yUm], ['Z', s?.zUm]] as const).filter(([, v]) => v).map(([k, v]) => `${k} ${+((v ?? 0) / 1000).toFixed(3)}`); return given.length ? `${given.join(' × ')} mm` : ''; };
/** A design's own ID, printed on its die as a QR code: the code it was given, or for a file without details the one its record's ID makes
 * (the API's design_code). */
export const designCode = (it: StorageItem) => it.specs?.code || `CAD-${it.id.slice(0, 8).toUpperCase()}`;
/** The design ID in what a scanner read: the ID alone, or a link that holds it. '' when there is none. */
export const readDesignCode = (text: string) => /(?:^|[=/])(CAD-[0-9A-F]{8,32})(?:$|[&#])/i.exec(text.trim())?.[1].toUpperCase() ?? '';
/** What a design costs, in paise: its finished weight at its category's price a gram. 0 without either. */
export const designCost = (it: StorageItem, categories: Counted[]) => {
 const name = it.specs?.category?.trim().toLowerCase(), price = name ? categories.find(c => c.name.toLowerCase() === name)?.pricePaise ?? 0 : 0;
 return Math.round((it.specs?.weightMg ?? 0) * price / 1000);
};
/** Makes one of a design's pictures its main one: the first, which the lists, the dies and the brochures show. The rest keep their order, and
 * the details stay as they are now, whoever changed them meanwhile. */
export async function mainPicture(it: StorageItem, id: string): Promise<StorageItem> {
 const s = (await api<Reply<StorageItem>>(`/storage/${it.id}`)).data.specs;
 return (await api<Reply<StorageItem>>(`/storage/${it.id}`, 'PATCH', { specs: { ...s, images: [id, ...(s?.images ?? []).filter(x => x !== id)] } })).data;
}
export const stonesTotal = (s?: Specs) => { const pcs = (s?.stones ?? []).reduce((n, r) => n + (r.pieces ?? 0), 0), ct = (s?.stones ?? []).reduce((n, r) => n + (r.caratMilli ?? 0), 0); return pcs ? `${pcs} ${pcs === 1 ? 'stone' : 'stones'}${ct ? ` · ${ct / 1000} ct` : ''}` : ''; };
// A file's address. Shown in the page it carries the file's version, so the browser keeps what it got until the file changes.
// view: for the 3D viewer, which only looks at the file.
export function fileUrl(item: StorageItem, o: { inline?: boolean; quality?: string; view?: boolean } = {}) {
 const p = new URLSearchParams();
 if (o.inline) { p.set('inline', '1'); p.set('v', String(new Date(item.updatedAt).getTime())); }
 if (o.quality && o.quality !== 'original') p.set('quality', o.quality);
 if (o.view) p.set('view', '1');
 return `/api/storage/${item.id}/file${p.size ? `?${p}` : ''}`;
}
// A download goes through the browser itself: it starts at once, shows its own progress and writes to the disk as it comes. (Read
// into the page first, as before v1.74, a large file waited whole in memory before it was saved.)
export const download = (item: StorageItem) => takeFile(fileUrl(item), item.name);
export const downloadAll = (items: StorageItem[]) => takeFiles(items.map(i => ({ url: fileUrl(i), name: i.name })));

// ----- uploads -----
// Parts and small files go up several at once: on a fast line what takes time is waiting for the server's answer to each, so one
// after another most of the line stood idle.
const lanes = 6, partBytes = 8 << 20, tries = 5;
let busy = 0;
const waiting: (() => void)[] = [];
async function lane<T>(run: () => Promise<T>): Promise<T> {
 if (busy >= lanes) await new Promise<void>(go => waiting.push(go));
 busy++;
 try { return await run(); } finally { busy--; waiting.shift()?.(); }
}
// Meshes, drawings and documents shrink a good deal when packed (an STL to about half), so they go up in fewer bytes; photos, videos and
// zips do not and go as they are. A piece from the middle of the file tells which it is.
const packs = typeof CompressionStream !== 'undefined';
const packed = async (blob: Blob) => new Response(blob.stream().pipeThrough(new CompressionStream('gzip'))).blob();
async function shrinks(file: File) {
 if (!packs || file.size < 64 << 10 || /^(image|video|audio)\//.test(file.type)) return false;
 try {
  const from = Math.max(0, Math.floor(file.size / 2) - (256 << 10)), piece = file.slice(from, Math.min(file.size, from + (512 << 10)));
  return (await packed(piece)).size < piece.size * 0.9;
 } catch { return false; }
}
const pause = (ms: number) => new Promise(done => setTimeout(done, ms));
const failedStatus = (e: unknown) => (e as { status?: number }).status ?? 0;
// A dropped connection, a busy server or a slow one is worth another try; a refusal is not.
const again = (e: unknown) => { const s = failedStatus(e); return !s || s >= 500 || s === 408 || s === 429; };
/** Where a file goes: a folder, or the place of another file (replace); hide keeps a new one private from its first moment. */
export interface UploadTo { parentId?: string; replace?: string; hide?: boolean }
/** Uploads one file; progress hears the bytes gone so far. */
export async function uploadFile(file: File, to: UploadTo, progress: (loaded: number) => void): Promise<StorageItem> {
 const thumb = file.type.startsWith('image/') ? await smallCopy(file) : null;
 const pack = await shrinks(file);
 const form = new FormData();
 if (thumb) form.append('thumb', thumb, 'thumb.jpg');
 if (file.size <= partBytes && !to.replace) {
  form.append('parentId', to.parentId ?? '');
  if (to.hide) form.append('private', '1');
  // gz goes before the file: the server unpacks it as it comes.
  if (pack) { form.append('gz', '1'); form.append('file', new Blob([await packed(file)], { type: file.type }), file.name); }
  else form.append('file', file);
  return (await lane(() => sendFile<Reply<StorageItem>>('/storage/files', form, p => progress(Math.round(file.size * p / 100))))).data;
 }
 const { id, chunk } = (await api<Reply<{ id: string; chunk: number }>>('/storage/uploads', 'POST', { name: file.name, size: file.size, mime: file.type, parentId: to.parentId ?? '', replace: to.replace ?? '', private: !!to.hide })).data;
 const gone = new Map<number, number>();
 const told = (at: number, n: number) => { gone.set(at, n); progress([...gone.values()].reduce((a, b) => a + b, 0)); };
 let stopped = false;
 const part = (at: number) => lane(async () => {
  const blob = file.slice(at, Math.min(file.size, at + chunk));
  const body = pack ? await packed(blob) : blob, scale = blob.size / Math.max(1, body.size);
  for (let n = 1; !stopped; n++) {
   try { await sendPart(`/storage/uploads/${id}?offset=${at}${pack ? '&gz=1' : ''}`, body, loaded => told(at, Math.min(Math.round(loaded * scale), blob.size))); told(at, blob.size); return; }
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
