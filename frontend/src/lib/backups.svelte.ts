import { api, sendPart, type Reply } from './api';
import { used } from './idle';
import type { Backup } from './types';
// Backups come back to a server as zips of a gigabyte and more, and going back into it takes minutes (backend backup.rs). Both go on while
// root looks at another page of the master console, so they are kept here and not in Backups.svelte.

/** Where the server is with a zip on its way: it takes parts of chunk bytes, and received of them are there. */
interface Begun { id: string; chunk: number; received: number }
/** How often in a row a part may fail before the upload stops: with the waits between, about four minutes without a line. */
const tries = 12;
const wait = (ms: number) => new Promise(done => setTimeout(done, ms));
// Closing the page ends an upload, so the browser asks first.
const stay = (e: BeforeUnloadEvent) => e.preventDefault();

/** A zip on its way up, in parts. What stopped goes on where it was, also when the same file is chosen again after the page was closed: the server
 * knows it by its name, size and time. */
export class BackupUpload {
 file = $state.raw<File | null>(null);
 loaded = $state(0);
 going = $state(false);
 /** Why it stopped. */
 error = $state('');
 /** Root's password is asked for again before it goes on (428). */
 locked = $state(false);
 /** Since when, and from which byte on, for the speed. */
 since = 0;
 from = 0;
 // One stopped or begun anew leaves its last part to come back to nothing.
 private run = 0;

 /** Sends the zip, or goes on with it, and answers the backup it became; null when it stopped. */
 async send(file = this.file): Promise<Backup | null> {
  if (!file || this.going) return null;
  const run = ++this.run;
  Object.assign(this, { file, going: true, error: '', locked: false });
  addEventListener('beforeunload', stay);
  try {
   while (run === this.run) {
    const now = (await api<Reply<Backup | Begun>>('/backups/uploads', 'POST', { name: file.name, size: file.size, modified: file.lastModified })).data;
    if (run !== this.run) return null;
    if (!('chunk' in now)) { this.file = null; return now; }
    await this.parts(run, file, now);
   }
   return null;
  } catch (e) {
   if (run !== this.run) return null;
   if ((e as { status?: number }).status === 428) this.locked = true; else this.error = (e as Error).message;
   return null;
  } finally { removeEventListener('beforeunload', stay); if (run === this.run) this.going = false; }
 }
 private async parts(run: number, file: File, { id, chunk, received: at }: Begun) {
  Object.assign(this, { loaded: at, from: at, since: performance.now() });
  for (let failed = 0; at < file.size && run === this.run;) {
   try {
    const { received } = await sendPart(`/backups/uploads/${id}?at=${at}`, file.slice(at, at + chunk), n => { if (run === this.run) this.loaded = at + n; });
    // A part whose answer was lost is there all the same: the server says where to go on.
    if (received > at) failed = 0; else if (++failed > tries) throw Object.assign(new Error('The upload does not get on; try again'), { status: 409 });
    at = received;
   } catch (e) {
    const status = (e as { status?: number }).status;
    // No line, or a server that is busy or starts again: it may be back in a moment. Anything else is an answer.
    if ((status && status !== 429 && status < 500) || status === 507 || ++failed > tries) throw e;
    await wait(Math.min(30_000, 500 * 2 ** failed));
   }
   if (run === this.run) this.loaded = at;
  }
 }
 stop() { this.run++; Object.assign(this, { file: null, going: false, error: '', locked: false, loaded: 0 }); }
}
export const uploads = { database: new BackupUpload(), files: new BackupUpload() };

/** How a restore stands (Restoring in backup.rs). database: the records go back too, so an open page is of before. */
export interface Restoring { key: string; step: 'fetch' | 'check' | 'safety' | 'files' | 'database' | 'settle' | 'done' | 'failed'; done: number; all: number; message: string; database: boolean }
const endKey = 'annexprime-restored';

/** The restore under way, asked for every second. The question names the restore and needs no sign-in, as the accounts are being replaced
 * meanwhile. */
class Restore {
 now = $state.raw<Restoring | null>(null);
 /** The server has not answered for a while. */
 away = $state(false);
 /** How the last one ended, also after the page loaded again. */
 end = $state.raw<{ well: boolean; message: string; database: boolean } | null>(null);
 private following = false;
 constructor() { try { const kept = sessionStorage.getItem(endKey); if (kept) { sessionStorage.removeItem(endKey); this.end = JSON.parse(kept); } } catch { /* no storage */ } }

 /** Begins to put a backup back, with the other part of it when there is one (also). */
 async start(b: Backup, also?: Backup): Promise<Restoring> {
  const { data } = await api<Reply<{ key: string }>>(`/backups/${b.id}/restore`, 'POST', { confirm: 'RESTORE', also: also?.id ?? '' });
  return { key: data.key, step: 'check', done: 0, all: 0, message: '', database: [b, also].some(x => x && x.part !== 'files') };
 }
 /** Follows it to its end, and says whether it got there: the second to ask about the same one gets no. */
 async follow(from: Restoring): Promise<boolean> {
  if (this.following) return false;
  this.following = true; this.now = from; this.end = null;
  let failed = 0;
  try {
   for (;;) {
    await wait(1000);
    // Nobody touches the page meanwhile, and nobody is to be signed out of it for that.
    used();
    const r = await fetch(`/api/backups/restoring/${from.key}`).catch(() => null);
    if (r?.ok) { this.now = ((await r.json()) as Reply<Restoring>).data; failed = 0; }
    // The server that ran it is gone, and what it was doing with it.
    else if (r?.status === 404) this.now = { ...this.now, step: 'failed', message: 'The server stopped while it was restoring. Restore the safety backup made just before it, then try again.' };
    else failed++;
    this.away = failed > 5;
    if (this.now.step === 'done' || this.now.step === 'failed') break;
   }
   this.end = { well: this.now.step === 'done', message: this.now.message, database: this.now.database };
   return true;
  } finally { this.following = false; this.now = null; this.away = false; }
 }
 /** The accounts, the companies and all else this page holds are of before: it opens again, and still says how the restore ended. */
 reload() { try { sessionStorage.setItem(endKey, JSON.stringify(this.end)); } catch { /* no storage */ } location.reload(); }
}
export const restore = new Restore();
