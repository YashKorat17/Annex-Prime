import { drawMesh, type CadTone } from './caddraw';
import type { CadAnswer, CadJob } from './cadworker';
import type { Shape } from './cadmesh';
import { fileUrl, type StorageItem } from './storage';
export { cadTones, type CadTone } from './caddraw';
// CAD files in the browser: the shape of one for the 3D viewer (CadView.svelte), and a picture of one for the lists, the dies and the
// brochures. All the work is the browser's own, the server only hands the file over. cadworker.ts reads STL, OBJ, Rhino's 3DM and the
// STEP family beside the page; the kinds three.js reads (cadloaders.ts) are read in the page.

const byWorker = ['stl', 'obj', '3dm', 'step', 'stp', 'iges', 'igs', 'brep', 'brp'];
const byPage = ['ply', '3mf', 'amf', 'glb', 'gltf', 'fbx', 'dae', '3ds'];
// Reading a file takes some ten times its size in memory: a phone has room for less than a computer.
const small = matchMedia('(pointer: coarse)').matches || ((navigator as { deviceMemory?: number }).deviceMemory ?? 8) <= 4;
const maxBytes = (small ? 80 : 300) << 20;
const kindOf = (name: string) => /\.([a-z0-9]+)$/i.exec(name)?.[1].toLowerCase() ?? '';
/** Whether a file is one that opens in 3D here, by its name. */
export const isCad = (name: string) => { const k = kindOf(name); return byWorker.includes(k) || byPage.includes(k); };
/** Why a file's shape cannot be read here; '' when it can. */
const problem = (name: string, size: number) => !isCad(name) ? 'This kind of file opens only in the program that made it. Save it as STL, OBJ, 3DM or STEP too, or add a picture to it in the CAD Designer.'
 : size > maxBytes ? `This file is too large to open ${small ? 'on this device; try a computer' : 'here'}. Add a picture to it in the CAD Designer.` : '';
/** Why a design's file cannot be drawn here; '' when it can. */
export const cadProblem = (i: StorageItem) => problem(i.name, i.size) || (!i.canDownload || i.oneTime ? 'You may see this design, but not its file. Ask for a picture of it.' : '');

// ----- the worker -----
// One worker reads the files one after another, as a large one fills much of the memory. It goes once nothing is asked of it for a
// while, and with it the memory its libraries took.
const libraries: Record<string, () => Promise<{ default: string }>> = { rhino: () => import('rhino3dm/rhino3dm.wasm?url'), occt: () => import('occt-import-js/dist/occt-import-js.wasm?url') };
let worker: Worker | null = null, given = new Set<string>(), last = 0, rest: ReturnType<typeof setTimeout> | undefined, line: Promise<unknown> = Promise.resolve();
function stop() { worker?.terminate(); worker = null; given = new Set(); }
async function ask(job: Omit<CadJob, 'id' | 'wasm'>): Promise<CadAnswer> {
 clearTimeout(rest);
 worker ??= new Worker(new URL('./cadworker.ts', import.meta.url), { type: 'module' });
 const need = job.kind === '3dm' ? 'rhino' : ['stl', 'obj'].includes(job.kind) ? '' : 'occt', on = worker, id = ++last;
 let wasm: ArrayBuffer | undefined;
 if (need && !given.has(need)) {
  const res = await fetch((await libraries[need]()).default);
  if (!res.ok) throw new Error('The 3D reader did not load. Check the connection and try again.');
  wasm = await res.arrayBuffer(); given.add(need);
 }
 try {
  return await new Promise<CadAnswer>((done, failed) => {
   // A file no reader gets to the end of must not hold up the others.
   const late = setTimeout(() => { stop(); failed(new Error('This file takes too long to read here.')); }, 240_000);
   on.onmessage = (e: MessageEvent<CadAnswer>) => { if (e.data.id !== id) return; clearTimeout(late); if (e.data.why) failed(new Error(e.data.why)); else done(e.data); };
   on.onerror = () => { clearTimeout(late); stop(); failed(new Error('This device could not read the file. It may be too large for its memory.')); };
   on.postMessage({ ...job, id, wasm } satisfies CadJob, wasm ? [job.data, wasm] : [job.data]);
  });
 } finally { rest = setTimeout(stop, 30_000); }
}
// Each waits for the one before it, whatever became of that one.
function inLine<T>(run: () => Promise<T>): Promise<T> { const mine = line.then(run, run); line = mine.catch(() => {}); return mine; }

// ----- the file -----
/** Where a file comes from: one of Storage's, or one just chosen on this device, which is not asked of the server at all. */
export type CadSource = StorageItem | File;
async function bytesOf(from: CadSource, gone?: (percent: number) => void): Promise<ArrayBuffer> {
 if (from instanceof File) return from.arrayBuffer();
 // view: the server notes it as looked at in 3D, not as downloaded.
 const res = await fetch(fileUrl(from, { inline: true, view: true }), { credentials: 'same-origin' });
 if (!res.ok) throw new Error((await res.json().catch(() => ({})) as { error?: string }).error || 'The file could not be read. Try again.');
 if (!gone || !res.body) return res.arrayBuffer();
 const parts: Uint8Array<ArrayBuffer>[] = [], reader = res.body.getReader(); let n = 0;
 for (let r = await reader.read(); !r.done; r = await reader.read()) { parts.push(r.value); n += r.value.length; gone(Math.min(100, Math.round(n * 100 / Math.max(1, from.size)))); }
 return new Blob(parts).arrayBuffer();
}
function check(from: CadSource) { const why = from instanceof File ? problem(from.name, from.size) : cadProblem(from); if (why) throw new Error(why); }

/** The shape of a CAD file, for the 3D viewer. gone hears how much of it has come, in percent. */
export async function cadShape(from: CadSource, gone?: (percent: number) => void): Promise<Shape> {
 check(from);
 const kind = kindOf(from.name), data = await bytesOf(from, gone);
 if (byPage.includes(kind)) return (await import('./cadloaders')).readShape(kind, data);
 return (await inLine(() => ask({ kind, data }))).shape!;
}
/** A picture of a CAD file, as a square JPEG. Of one in Storage, reading it this way does not count as downloading it. */
export async function cadImage(from: CadSource, tone: CadTone, size = 1200): Promise<Blob> {
 check(from);
 const kind = kindOf(from.name), data = await bytesOf(from);
 if (byPage.includes(kind)) return drawMesh((await (await import('./cadloaders')).readShape(kind, data)).tri, tone, size);
 const got = await inLine(() => ask({ kind, data, tone, size }));
 return got.blob ?? drawMesh(got.shape!.tri, tone, size);
}
