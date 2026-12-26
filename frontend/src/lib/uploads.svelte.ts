import { toast } from 'svelte-sonner';
import { api, type Reply } from './api';
import { cadImage, cadProblem, isCad, type CadSource } from './cadimage';
import type { Dropped } from './dropfiles';
import { uploadFile, type StorageItem, type StorageList, type UploadTo } from './storage';
import { bytes } from './types';
// Several files going up from one page (Storage, the CAD Designer): what is on its way, for UploadBar, and what became of them.
type Room = Pick<StorageList, 'usedBytes' | 'limitBytes' | 'unlimited'>;
/** What the upload window was told (UploadFiles.svelte): the files with their own folders, the folder they go in, who sees them and, for
 * designs, the category. closed: that folder is private already, and what is in it with it. */
export interface UploadPlan { files: Dropped[]; folder: string; closed: boolean; hide: boolean; category?: string }
/** The store's part in keeping a drawn picture. */
export interface Keeper { addImage(file: File, use: 'cad'): Promise<string> }

/** Whether a design's shape can be drawn as its picture: it has none yet, and the person may change it. */
export const undrawn = (d: StorageItem) => d.type === 'file' && !!d.canChange && !d.specs?.images?.length && !cadProblem(d);
/** Draws a design's picture in the browser and keeps it on the design, before those it has: the dies show the same one, by its ID. from is
 * the file just sent up, so it is not fetched again. */
export async function keepPicture(store: Keeper, d: StorageItem, from: CadSource = d): Promise<StorageItem> {
 const blob = await cadImage(from, /silver/i.test(`${d.specs?.category ?? ''} ${d.name}`) ? 'silver' : 'gold');
 const id = await store.addImage(new File([blob], `${d.name.replace(/\.[a-z0-9]{2,5}$/i, '')}.jpg`, { type: 'image/jpeg' }), 'cad');
 // Somebody may have written its details while it was drawn: the picture is added to them as they are now.
 const s = (await api<Reply<StorageItem>>(`/storage/${d.id}`)).data.specs;
 return (await api<Reply<StorageItem>>(`/storage/${d.id}`, 'PATCH', { specs: { ...s, images: [id, ...(s?.images ?? [])].slice(0, 12) } })).data;
}

export class Uploads {
 now = $state<{ name: string; loaded: number; total: number; startedAt: number } | null>(null);
 /** The pictures of designs being drawn. */
 drawing = $state<{ done: number; total: number } | null>(null);
 /** The last upload that came through: ids are the files and folders whose privacy was chosen with it, for UploadBar to change. */
 done = $state<{ count: number; ids: string[]; hide: boolean; closed: boolean } | null>(null);
 /** Sends the files, says how it went, and answers those that arrived with the file each was. room is the list they join, for the space left. */
 async send(files: File[], to: UploadTo | ((i: number) => UploadTo), room: Room): Promise<{ item: StorageItem; file: File; at: number }[]> {
  if (!files.length || this.now || !this.fits(files, room)) return [];
  const total = files.reduce((n, f) => n + f.size, 0), target = typeof to === 'function' ? to : () => to;
  this.now = { name: files.length > 1 ? `${files.length} files` : files[0].name, loaded: 0, total, startedAt: performance.now() };
  const loaded = files.map(() => 0), bad: string[] = [], good: { item: StorageItem; file: File; at: number }[] = [];
  const told = (i: number, n: number) => { loaded[i] = n; if (this.now) this.now.loaded = loaded.reduce((a, b) => a + b, 0); };
  // Four files at a time; uploadFile keeps the parts of all of them to a few requests together.
  let next = 0;
  const worker = async () => {
   for (let i = next++; i < files.length; i = next++) {
    try { good.push({ item: await uploadFile(files[i], target(i), n => told(i, n)), file: files[i], at: i }); told(i, files[i].size); }
    catch (err) { bad.push(`${files[i].name}: ${(err as Error).message}`); }
   }
  };
  await Promise.all(Array.from({ length: Math.min(4, files.length) }, worker));
  this.now = null;
  if (good.length) toast.success(target(0).replace ? 'The new file is in place' : good.length > 1 ? `${good.length} files uploaded` : 'File uploaded');
  for (const b of bad.slice(0, 3)) toast.error(b);
  return good;
 }
 private fits(files: File[], room: Room): boolean {
  const total = files.reduce((n, f) => n + f.size, 0), left = room.limitBytes - room.usedBytes;
  const empty = files.find(f => !f.size), large = files.find(f => f.size > 2 * 1024 ** 3);
  const why = empty ? `${empty.name} is empty.` : large ? `${large.name} is over 2 GB. Choose a smaller file.`
   : !room.unlimited && total > left ? `Not enough storage: ${bytes(total)} needed, ${bytes(Math.max(0, left))} left.` : '';
  if (why) toast.error(why);
  return !why;
 }
 /** Carries out what the upload window was told: makes the folders that came along (one of the same name is used again), sends the files and
  * sorts them into their category. Answers the files that arrived, and the folder to go to: the one that was dropped, when it was one. */
 async carry(plan: UploadPlan, room: Room): Promise<{ good: { item: StorageItem; file: File }[]; folder: string }> {
  this.done = null;
  if (this.now || !this.fits(plan.files.map(f => f.file), room)) return { good: [], folder: plan.folder };
  // Where each folder that came along is now. One made private here has its files follow it, and so does a person named on it later:
  // a file private by itself would stay closed to them.
  type Place = { id: string; closed: boolean };
  const places = new Map<string, Promise<Place>>([['', Promise.resolve({ id: plan.folder, closed: plan.closed })]]), ids: string[] = [], fresh = new Set<string>();
  const inside = new Map<string, Promise<StorageItem[]>>();
  const place = (path: string): Promise<Place> => {
   const known = places.get(path);
   if (known) return known;
   const made = (async () => {
    const cut = path.lastIndexOf('/'), name = path.slice(cut + 1), over = await place(cut < 0 ? '' : path.slice(0, cut));
    if (!fresh.has(over.id)) {
     if (!inside.has(over.id)) inside.set(over.id, api<Reply<StorageList>>(`/storage?${new URLSearchParams(over.id ? { parent: over.id } : {})}`).then(r => r.data.items));
     const there = (await inside.get(over.id)!).find(i => i.type === 'folder' && i.name === name && i.canChange);
     if (there) return { id: there.id, closed: over.closed || !!there.private };
    }
    const hide = plan.hide && !over.closed, f = (await api<Reply<StorageItem>>('/storage/folders', 'POST', { parentId: over.id, name, private: hide })).data;
    fresh.add(f.id); if (!over.closed && !fresh.has(over.id)) ids.push(f.id);
    return { id: f.id, closed: over.closed || hide };
   })();
   places.set(path, made);
   return made;
  };
  const at: Place[] = [];
  // One folder after another: a folder has to be there before the one inside it.
  try { for (const f of plan.files) at.push(await place(f.path)); } catch (e) { toast.error((e as Error).message); return { good: [], folder: plan.folder }; }
  const sent = await this.send(plan.files.map(f => f.file), i => ({ parentId: at[i].id, hide: plan.hide && !at[i].closed }), room);
  const good = await Promise.all(sent.map(async g => {
   if (!plan.category) return g;
   try { return { ...g, item: (await api<Reply<StorageItem>>(`/storage/${g.item.id}`, 'PATCH', { specs: { ...g.item.specs, category: plan.category } })).data }; } catch (e) { toast.error((e as Error).message); return g; }
  }));
  // A file in a folder made here follows that folder; the others are said for themselves.
  for (const g of good) if (!at[g.at].closed && !fresh.has(at[g.at].id)) ids.push(g.item.id);
  if (good.length) this.done = { count: good.length, ids, hide: plan.hide, closed: plan.closed };
  const tops = new Set(plan.files.map(f => f.path.split('/')[0]));
  return { good, folder: tops.size === 1 && !tops.has('') ? (await place([...tops][0])).id : plan.folder };
 }
 /** Draws the pictures of designs one after another, in the browser alone. One that cannot be drawn is left without; why is said once. */
 async draw(store: Keeper, list: { item: StorageItem; file?: File }[]): Promise<number> {
  const todo = list.filter(({ item }) => item.canChange && isCad(item.name) && !cadProblem(item));
  if (!todo.length || this.drawing) return 0;
  this.drawing = { done: 0, total: todo.length };
  let n = 0; const bad: string[] = [];
  for (const { item, file } of todo) {
   try { await keepPicture(store, item, file ?? item); n++; } catch (e) { bad.push(`${item.name}: ${(e as Error).message}`); }
   this.drawing = { done: this.drawing.done + 1, total: todo.length };
  }
  this.drawing = null;
  if (bad.length) toast.warning(bad.length > 1 ? `${bad.length} files have no picture. ${bad[0]}` : `No picture. ${bad[0]}`);
  return n;
 }
}
