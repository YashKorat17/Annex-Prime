import type { Object3D } from 'three';
import { LoadingManager, Vector3, type BufferGeometry, type InstancedMesh, type Mesh } from 'three';
import type { Shape } from './cadmesh';
// The CAD and 3D files three.js reads: PLY, 3MF, AMF, GLB and GLTF, FBX, DAE and 3DS. Some of its readers need the page (they read XML
// with it), so these are read here and not in the worker. Only the shape is taken: colours and pictures on it are left.

// A file may name others by their address, and reading those would send requests from the page of whoever opened it, signed in as
// they are. Only what the file holds itself is read; anything else comes back empty.
const inside = new LoadingManager().setURLModifier(url => /^(data|blob):/i.test(url) ? url : 'data:,');

async function open(kind: string, data: ArrayBuffer): Promise<Object3D | BufferGeometry> {
 const text = () => new TextDecoder().decode(data);
 switch (kind) {
  case 'ply': return new (await import('three/examples/jsm/loaders/PLYLoader.js')).PLYLoader(inside).parse(data);
  case '3mf': return new (await import('three/examples/jsm/loaders/3MFLoader.js')).ThreeMFLoader(inside).parse(data);
  case 'amf': return new (await import('three/examples/jsm/loaders/AMFLoader.js')).AMFLoader(inside).parse(data);
  case 'fbx': return new (await import('three/examples/jsm/loaders/FBXLoader.js')).FBXLoader(inside).parse(data, '');
  case '3ds': return new (await import('three/examples/jsm/loaders/TDSLoader.js')).TDSLoader(inside).parse(data, '');
  case 'dae': { const got = new (await import('three/examples/jsm/loaders/ColladaLoader.js')).ColladaLoader(inside).parse(text(), ''); if (!got) throw new Error('This file could not be read.'); return got.scene; }
  default: return (await new (await import('three/examples/jsm/loaders/GLTFLoader.js')).GLTFLoader(inside).parseAsync(data, '')).scene;
 }
}
function corners(g: BufferGeometry) { return g.index ? g.index.count : g.attributes.position?.count ?? 0; }
export async function readShape(kind: string, data: ArrayBuffer): Promise<Shape> {
 let got: Object3D | BufferGeometry;
 try { got = await open(kind, data); } catch { throw new Error(kind === 'gltf' ? 'This GLTF keeps its shape in other files beside it. Save it as GLB, which holds everything.' : 'This file could not be read. It may be damaged.'); }
 const meshes: { g: BufferGeometry; mesh?: Mesh }[] = [];
 if ('isBufferGeometry' in got) meshes.push({ g: got as BufferGeometry });
 else { got.updateMatrixWorld(true); got.traverse(o => { const m = o as Mesh; if (m.isMesh && m.visible && !(o as InstancedMesh).isInstancedMesh) meshes.push({ g: m.geometry, mesh: m }); }); }
 const tri = new Float32Array(meshes.reduce((n, m) => n + corners(m.g) - corners(m.g) % 3, 0) * 3), v = new Vector3();
 let o = 0;
 for (const { g, mesh } of meshes) {
  const at = g.attributes.position, n = corners(g) - corners(g) % 3;
  for (let i = 0; i < n; i++) { v.fromBufferAttribute(at, g.index ? g.index.getX(i) : i); if (mesh) v.applyMatrix4(mesh.matrixWorld); tri[o++] = v.x; tri[o++] = v.y; tri[o++] = v.z; }
 }
 return { tri, mm: kind === '3mf' || kind === 'amf' || kind === 'ply' };
}
