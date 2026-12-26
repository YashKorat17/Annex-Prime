// Reading a CAD file into triangles: three corners of three numbers each, one after another. STL and OBJ are read here; Rhino's 3DM
// and the STEP family by their own libraries (rhino3dm, occt-import-js), which come as WebAssembly the page hands over. All of it
// runs in cadworker.ts, so the page stays quick while a large file is read.

/** A file's shape. mm: its numbers are millimetres. note: what of it does not show. */
export interface Shape { tri: Float32Array; mm: boolean; note?: string }
interface Part { at: ArrayLike<number>; index?: ArrayLike<number> }
// Where an instance of a block stands: 16 numbers, row by row.
type Place = ArrayLike<number>;

function toTriangles(parts: { part: Part; place?: Place }[]): Float32Array {
 const out = new Float32Array(parts.reduce((n, { part }) => n + (part.index?.length ?? part.at.length / 3) * 3, 0));
 let o = 0;
 for (const { part: { at, index }, place: m } of parts) {
  const corners = index?.length ?? at.length / 3;
  for (let i = 0; i < corners; i++) {
   const p = (index ? index[i] : i) * 3, x = at[p], y = at[p + 1], z = at[p + 2];
   if (m) { out[o++] = m[0] * x + m[1] * y + m[2] * z + m[3]; out[o++] = m[4] * x + m[5] * y + m[6] * z + m[7]; out[o++] = m[8] * x + m[9] * y + m[10] * z + m[11]; }
   else { out[o++] = x; out[o++] = y; out[o++] = z; }
  }
 }
 return out;
}

export function readSTL(data: ArrayBuffer): Float32Array {
 const view = new DataView(data), n = data.byteLength >= 84 ? view.getUint32(80, true) : 0;
 // Binary files may start with "solid" too, so the length tells the two apart: 84 bytes, then 50 a triangle.
 if (n && data.byteLength >= 84 + n * 50) {
  const out = new Float32Array(n * 9);
  for (let t = 0, at = 96, i = 0; t < n; t++, at += 50) for (let k = 0; k < 9; k++) out[i++] = view.getFloat32(at + k * 4, true);
  return out;
 }
 const out: number[] = [], corner = /vertex\s+(\S+)\s+(\S+)\s+(\S+)/gi, text = new TextDecoder().decode(data);
 for (let m = corner.exec(text); m; m = corner.exec(text)) out.push(+m[1], +m[2], +m[3]);
 return new Float32Array(out.slice(0, out.length - out.length % 9));
}
export function readOBJ(data: ArrayBuffer): Float32Array {
 const points: number[] = [], out: number[] = [];
 for (const line of new TextDecoder().decode(data).split('\n')) {
  if (line.startsWith('v ')) { const p = line.trim().split(/\s+/); points.push(+p[1], +p[2], +p[3]); }
  else if (line.startsWith('f ')) {
   // A corner is "point/texture/normal"; a negative point counts back from the last one. A face of more corners is a fan of triangles.
   const face = line.trim().split(/\s+/).slice(1).map(c => { const n = parseInt(c); return (n < 0 ? points.length / 3 + n : n - 1) * 3; });
   for (let i = 1; i + 1 < face.length; i++) for (const at of [face[0], face[i], face[i + 1]]) out.push(points[at], points[at + 1], points[at + 2]);
  }
 }
 return new Float32Array(out);
}

// ----- STEP, IGES and BREP -----
interface Occt { ReadFile(kind: string, data: Uint8Array, params: object): { success: boolean; meshes?: { attributes: { position: { array: number[] } }; index: { array: number[] } }[] } }
/** The curves are cut into triangles fine enough for a ring's round edge to look round. */
export async function readSTEP(data: ArrayBuffer, kind: 'step' | 'iges' | 'brep', reader: Promise<Occt>): Promise<Shape> {
 const got = (await reader).ReadFile(kind, new Uint8Array(data), { linearUnit: 'millimeter', linearDeflectionType: 'bounding_box_ratio', linearDeflection: 0.0005, angularDeflection: 0.3 });
 if (!got.success) throw new Error('This file could not be read. It may be damaged, or hold no solid shape.');
 return { tri: toTriangles((got.meshes ?? []).map(m => ({ part: { at: m.attributes.position.array, index: m.index.array } }))), mm: true };
}

// ----- Rhino 3DM -----
// The little of rhino3dm used here. What it hands out lives in its own memory until delete() lets it go.
interface Held { delete(): void }
interface RhinoMesh extends Held { append(m: RhinoMesh): void; compact(): void; faces: { count: number }; toThreejsBuffers(yUp: boolean): { position: Float32Array; index: Uint32Array } }
interface RhinoGeometry extends Held { objectType: object; faces: Iterable<Held & { getMesh(kind: unknown): RhinoMesh | null }>; getMesh(kind: unknown): RhinoMesh | null; subdivide(times: number): boolean; toThreejsBuffers: RhinoMesh['toThreejsBuffers']; parentIdefId: string; xform: unknown }
interface RhinoObject extends Held { geometry: RhinoGeometry; attributes: { objectId: string; layerIndex: number; visible: boolean; isInstanceDefinitionObject: boolean } }
interface RhinoFile extends Held { objects: Iterable<RhinoObject>; layers: Iterable<Held & { index: number; isVisible: boolean }>; instanceDefinitions: Iterable<Held & { id: string; getObjectIds(): string[] }>; settings: { modelUnitSystem: object } }
export interface Rhino { Mesh: { new(): RhinoMesh; createFromSubDControlNet(g: RhinoGeometry): RhinoMesh | null }; MeshType: { Any: unknown }; Transform: { toFloatArray(t: unknown, rows: boolean): number[] }; File3dm: { fromByteArray(b: Uint8Array): RhinoFile | null }; getExceptionMessage(e: unknown): string | string[] }
// 'ObjectType_Brep' is Brep.
const nameOf = (value: object) => value.constructor.name.replace(/^[^_]*_/, '');

/** Rhino keeps its curved surfaces with the meshes it last drew them with, and those are what shows: a file saved small has none. */
export async function read3DM(data: ArrayBuffer, reader: Promise<Rhino>): Promise<Shape> {
 const rhino = await reader;
 let file: RhinoFile | null = null;
 try {
  file = rhino.File3dm.fromByteArray(new Uint8Array(data));
  if (!file) throw new Error('This is not a Rhino file, or it is damaged.');
  const taken = (mesh: RhinoMesh | null): Part | null => { if (!mesh) return null; const b = mesh.toThreejsBuffers(false); mesh.delete(); return b.position.length ? { at: b.position, index: b.index } : null; };
  const meshOf = (g: RhinoGeometry, kind: string): Part | null => {
   if (kind === 'Mesh') { const b = g.toThreejsBuffers(false); return { at: b.position, index: b.index }; }
   if (kind === 'Extrusion') return taken(g.getMesh(rhino.MeshType.Any));
   if (kind === 'SubD') { g.subdivide(3); return taken(rhino.Mesh.createFromSubDControlNet(g)); }
   if (kind !== 'Brep') return null;
   const whole = new rhino.Mesh();
   for (const face of g.faces) { const m = face.getMesh(rhino.MeshType.Any); if (m) { whole.append(m); m.delete(); } face.delete(); }
   if (whole.faces.count) return taken(whole);
   whole.delete(); return null;
  };
  const shown = new Map<number, boolean>();
  for (const l of file.layers) { shown.set(l.index, l.isVisible); l.delete(); }
  // block: a part of a block's definition, which shows only where the block stands. bare: a surface without its mesh.
  type Thing = { id: string; part?: Part; block?: string; place?: Place; inside: boolean; on: boolean; bare: boolean };
  const things: Thing[] = [];
  for (const o of file.objects) {
   const g = o.geometry, a = o.attributes, kind = nameOf(g.objectType), solid = ['Brep', 'Extrusion', 'SubD', 'Surface'].includes(kind);
   const it = { id: a.objectId, inside: a.isInstanceDefinitionObject, on: a.visible && shown.get(a.layerIndex) !== false };
   if (kind === 'InstanceReference') things.push({ ...it, bare: false, block: g.parentIdefId, place: rhino.Transform.toFloatArray(g.xform, true) });
   else if (solid || kind === 'Mesh') { const part = meshOf(g, kind) ?? undefined; things.push({ ...it, part, bare: solid && !part }); }
   o.delete();
  }
  const byId = new Map(things.map(t => [t.id, t])), blocks = new Map<string, string[]>();
  for (const b of file.instanceDefinitions) { blocks.set(b.id, b.getObjectIds()); b.delete(); }
  const out: { part: Part; place?: Place }[] = []; let bare = 0;
  // A block may stand inside another: its place is then taken within the other's.
  const within = (a: Place | undefined, b: Place | undefined): Place | undefined => {
   if (!a || !b) return a ?? b;
   return Array.from({ length: 16 }, (_, i) => { const r = i >> 2, c = i % 4; return a[r * 4] * b[c] + a[r * 4 + 1] * b[4 + c] + a[r * 4 + 2] * b[8 + c] + a[r * 4 + 3] * b[12 + c]; });
  };
  const put = (t: Thing, place: Place | undefined, deep: number) => {
   if (t.part) out.push({ part: t.part, place });
   else if (t.bare) bare++;
   else if (t.block && deep < 8) for (const id of blocks.get(t.block) ?? []) { const x = byId.get(id); if (x) put(x, within(place, t.place), deep + 1); }
  };
  // What is hidden in Rhino stays hidden, unless everything is.
  const top = things.filter(t => !t.inside), on = top.filter(t => t.on);
  for (const t of on.length ? on : top) put(t, undefined, 0);
  if (!out.length && bare) throw new Error('This Rhino file was saved small, without the meshes that show it. Open it in Rhino, look at it shaded, and save it again without “Save Small”; or upload it as STL or STEP.');
  return { tri: toTriangles(out), mm: nameOf(file.settings.modelUnitSystem) === 'Millimeters', note: bare ? `${bare} ${bare === 1 ? 'part' : 'parts'} of this file cannot be shown: Rhino saved ${bare === 1 ? 'it' : 'them'} without a mesh.` : undefined };
 } catch (e) {
  if (e instanceof Error) throw e;
  // The library throws an object of its own.
  let why: string | string[] = ''; try { why = rhino.getExceptionMessage(e); } catch { /* it has nothing to say */ }
  throw new Error(`This Rhino file could not be read${why ? ` (${[why].flat().at(-1)})` : ''}.`);
 } finally { file?.delete(); }
}
