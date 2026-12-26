import { drawAngles, type CadTone } from './caddraw';
import { read3DM, readOBJ, readSTEP, readSTL, type Rhino, type Shape } from './cadmesh';
// The worker that reads CAD files and draws their pictures (cadimage.ts asks it), so neither the page nor the server does. The server
// sends it with a policy of its own (statics.rs): it reaches no network, so the page hands it the file and the libraries' WebAssembly.

/** wasm comes with the first file that needs its library. With a tone the answer is pictures, from the first so many
 * angles of cadAngles (caddraw.ts); without one it is the shape. */
export interface CadJob { id: number; kind: string; data: ArrayBuffer; wasm?: ArrayBuffer; tone?: CadTone; size?: number; angles?: number }
export interface CadAnswer { id: number; shape?: Shape; blobs?: Blob[]; why?: string }

const me = self as unknown as { onmessage: ((e: MessageEvent<CadJob>) => void) | null; postMessage(answer: CadAnswer, transfer?: Transferable[]): void };
const steps: Record<string, 'step' | 'iges' | 'brep'> = { step: 'step', stp: 'step', iges: 'iges', igs: 'iges', brep: 'brep', brp: 'brep' };
let rhino: Promise<Rhino> | undefined, occt: Parameters<typeof readSTEP>[2] | undefined;

async function read(job: CadJob): Promise<Shape> {
 const wasmBinary = job.wasm;
 if (job.kind === 'stl') return { tri: readSTL(job.data), mm: true };
 if (job.kind === 'obj') return { tri: readOBJ(job.data), mm: true };
 if (job.kind === '3dm') { rhino ??= import('rhino3dm').then(m => m.default({ wasmBinary }) as unknown as Promise<Rhino>); return read3DM(job.data, rhino); }
 occt ??= import('occt-import-js').then(m => m.default({ wasmBinary }));
 return readSTEP(job.data, steps[job.kind], occt);
}
me.onmessage = async ({ data: job }) => {
 try {
  const shape = await read(job);
  // A worker that cannot draw (an older Safari) gives the shape instead, and the page draws it.
  if (job.tone && typeof OffscreenCanvas !== 'undefined') me.postMessage({ id: job.id, blobs: await drawAngles(shape.tri, job.tone, job.size ?? 1200, job.angles ?? 1) });
  else me.postMessage({ id: job.id, shape }, [shape.tri.buffer]);
 } catch (e) { me.postMessage({ id: job.id, why: e instanceof Error ? e.message : 'This file could not be read.' }); }
};
