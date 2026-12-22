import { toast } from 'svelte-sonner';
import { uploadFile, type StorageItem, type StorageList } from './storage';
import { bytes } from './types';
// Several files going up from one page (Storage, the CAD Designer): what is on its way, for UploadBar, and what became of them.
export class Uploads {
 now = $state<{ name: string; loaded: number; total: number; startedAt: number } | null>(null);
 /** Sends the files, says how it went, and answers those that arrived. room is the list the files join, for the space left. */
 async send(files: File[], to: { parentId?: string; replace?: string }, room: Pick<StorageList, 'usedBytes' | 'limitBytes' | 'unlimited'>): Promise<StorageItem[]> {
  if (!files.length || this.now) return [];
  const total = files.reduce((n, f) => n + f.size, 0), left = room.limitBytes - room.usedBytes;
  for (const f of files) {
   if (!f.size) return toast.error(`${f.name} is empty.`), [];
   if (f.size > 2 * 1024 ** 3) return toast.error(`${f.name} is over 2 GB. Choose a smaller file.`), [];
  }
  if (!room.unlimited && total > left) return toast.error(`Not enough storage: ${bytes(total)} needed, ${bytes(Math.max(0, left))} left.`), [];
  this.now = { name: files.length > 1 ? `${files.length} files` : files[0].name, loaded: 0, total, startedAt: performance.now() };
  const loaded = files.map(() => 0), bad: string[] = [], good: StorageItem[] = [];
  const told = (i: number, n: number) => { loaded[i] = n; if (this.now) this.now.loaded = loaded.reduce((a, b) => a + b, 0); };
  // Four files at a time; uploadFile keeps the parts of all of them to a few requests together.
  let next = 0;
  const worker = async () => {
   for (let i = next++; i < files.length; i = next++) {
    try { good.push(await uploadFile(files[i], to, n => told(i, n))); told(i, files[i].size); }
    catch (err) { bad.push(`${files[i].name}: ${(err as Error).message}`); }
   }
  };
  await Promise.all(Array.from({ length: Math.min(4, files.length) }, worker));
  this.now = null;
  if (good.length) toast.success(to.replace ? 'The new file is in place' : good.length > 1 ? `${good.length} files uploaded` : 'File uploaded');
  for (const b of bad.slice(0, 3)) toast.error(b);
  return good;
 }
}
