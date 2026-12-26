import { toast } from 'svelte-sonner';
import { prepareImage } from './api';
import type { ERPRecord } from './types';
import type { WorkspaceStore } from './workspace.svelte';
// An order's photos and documents (backend general/orderfiles.rs): the design a customer sent, a signed slip, a measurement.
/** The most an order holds, and the largest one in bytes. */
export const mostOrderFiles = 20;
const mostBytes = 25 * 1048576;
/** What the file window offers. The API looks at the file itself again. */
export const orderFileTypes = 'image/*,.pdf,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.odt,.ods,.rtf,.txt,.csv';
export const isPhoto = (f: { name: string; type: string }) => f.type.startsWith('image/') || /\.(jpe?g|png|webp|heic|heif)$/i.test(f.name);
/** Why a file cannot go with an order, or ''. */
export const orderFileProblem = (f: File) => !isPhoto(f) && !/\.(pdf|docx?|xlsx?|pptx?|odt|ods|rtf|txt|csv)$/i.test(f.name) ? `${f.name}: add a photo, a PDF, or a Word, Excel, PowerPoint or text file.`
 : f.size > mostBytes && !isPhoto(f) ? `${f.name} is larger than 25 MB.` : '';
/** The files that can be added, up to the room left; what is wrong with the others shows as a toast. */
export function fitting(files: File[], room: number): File[] {
 const good = files.filter(f => { const wrong = orderFileProblem(f); if (wrong) toast.error(wrong); return !wrong; });
 if (good.length > room) toast.error(`An order holds up to ${mostOrderFiles} photos and documents.`);
 return good.slice(0, Math.max(0, room));
}
/** Where a file of an order is read: it downloads, or opens in the browser when inline. */
export const orderFileUrl = (order: string, file: string, inline = false) => `/api/records/orders/${order}/files/${file}${inline ? '?inline=1' : ''}`;
/** Those the browser shows by itself; every other document is downloaded. */
export const opensHere = (f: { type: string }) => f.type === 'application/pdf' || f.type === 'text/plain';

// Leaving the page while files go up would lose them, so the browser asks first.
let sending = 0;
const stay = (e: BeforeUnloadEvent) => e.preventDefault();
/** Sends files to a saved order one after another, telling how far it is. A photo goes up small, with a smaller copy for the lists.
 * One that fails is named and the others still go. */
export async function sendOrderFiles(store: WorkspaceStore, order: Pick<ERPRecord, 'id' | 'code'>, files: File[], step: (done: number) => void = () => {}): Promise<number> {
 let sent = 0;
 if (!sending++) window.addEventListener('beforeunload', stay);
 try {
  for (const [n, file] of files.entries()) {
   step(n);
   try {
    const form = new FormData();
    if (isPhoto(file)) {
     const { full, thumb } = await prepareImage(file, true, 'image/webp'), end = (b: Blob) => b.type === 'image/webp' ? '.webp' : '.jpg';
     form.append('file', full, file.name.replace(/\.[^.]*$/, '') + end(full));
     if (thumb) form.append('thumb', thumb, `thumb${end(thumb)}`);
    } else form.append('file', file, file.name);
    await store.addOrderFile(order.id, form);
    sent++;
   } catch (e) { toast.error(`${file.name} was not added to ${order.code}: ${(e as Error).message}`, { duration: 10_000 }); }
  }
 } finally { if (!--sending) window.removeEventListener('beforeunload', stay); }
 return sent;
}
/** The files chosen on a new order's form, sent once the order is saved while the page has moved on. */
export async function sendWaiting(store: WorkspaceStore, order: Pick<ERPRecord, 'id' | 'code'>, files: File[]) {
 const id = toast.loading(`Adding photos and documents to ${order.code}…`, { duration: Infinity });
 const sent = await sendOrderFiles(store, order, files, n => toast.loading(`Adding photos and documents to ${order.code}…`, { id, description: `${n + 1} of ${files.length}`, duration: Infinity }));
 toast.dismiss(id);
 if (sent) toast.success(`${sent === 1 ? '1 file' : `${sent} files`} added to ${order.code}`);
}
