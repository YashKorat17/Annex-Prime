// Drawing a shape as a picture, the way a photo of the piece would show it, in gold, silver or rose gold on white. It needs no 3D
// library and no graphics card: each triangle is put on a grid of pixels, the nearest one winning, at twice the size and then made
// smaller, which smooths the edges. It runs in cadworker.ts, or in the page where the browser's workers cannot draw.

export type CadTone = 'gold' | 'silver' | 'rose';
export const cadTones: Record<CadTone, { label: string; rgb: [number, number, number] }> = {
 gold: { label: 'Gold', rgb: [226, 172, 66] }, silver: { label: 'Silver', rgb: [188, 192, 198] }, rose: { label: 'Rose gold', rgb: [221, 150, 122] },
};

/** The sides a piece is drawn from, as radians around it from its front and up from level ground. The first is the way the 3D viewer opens
 * and the picture the lists show; from straight above there would be no telling which way is up, so the last stops a little short of it. */
export const cadAngles: { label: string; turn: number; lift: number }[] = [
 { label: 'Turned', turn: 0.5, lift: 0.42 }, { label: 'Front', turn: 0, lift: 0 }, { label: 'Side', turn: Math.PI / 2, lift: 0 }, { label: 'Top', turn: 0, lift: 1.4 },
];

const breathe = () => new Promise<void>(done => setTimeout(done));
const sheet = (side: number) => typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(side, side) : Object.assign(document.createElement('canvas'), { width: side, height: side });
const pen = (canvas: OffscreenCanvas | HTMLCanvasElement) => {
 const g = canvas.getContext('2d') as CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D | null;
 if (!g) throw new Error('This browser could not draw the picture.');
 return g;
};

type V3 = [number, number, number];
const dot = (a: V3, b: V3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a: V3, b: V3): V3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const unit = (a: V3): V3 => { const l = Math.hypot(...a) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };

/** How a piece stands: where its box starts and ends, which side of it is the front, and what is up. eye points to who looks at it. */
export function standing(tri: Float32Array, { turn, lift } = cadAngles[0]) {
 const lo: V3 = [Infinity, Infinity, Infinity], hi: V3 = [-Infinity, -Infinity, -Infinity];
 for (let i = 0; i < tri.length; i++) { const v = tri[i], k = i % 3; if (v < lo[k]) lo[k] = v; if (v > hi[k]) hi[k] = v; }
 const ext = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
 if (!tri.length || !ext.every(Number.isFinite) || Math.max(...ext) <= 0) throw new Error('This file holds no shape to draw.');
 // A ring lies along its finger and a pendant along its thickness: seen along the thinnest side, turned a little and from a
 // little above, a piece shows its face. Between two alike the front (Y) is taken, the way CAD programs stand a ring.
 const thin = Math.min(...ext) * 1.05, axis = ext[1] <= thin ? 1 : ext[2] <= thin ? 2 : 0;
 const front: V3 = axis === 1 ? [0, -1, 0] : axis === 2 ? [0, 0, 1] : [1, 0, 0], above: V3 = axis === 2 ? [0, 1, 0] : [0, 0, 1];
 const side = cross(above, front);
 const eye = unit([0, 1, 2].map(k => Math.cos(lift) * (Math.cos(turn) * front[k] + Math.sin(turn) * side[k]) + Math.sin(lift) * above[k]) as V3);
 return { lo, hi, ext: ext as V3, above, eye };
}

/** Draws triangles as a square JPEG, size pixels a side, seen from one of cadAngles. */
export async function drawMesh(tri: Float32Array, tone: CadTone, size: number, angle = cadAngles[0]): Promise<Blob> {
 const { above, eye } = standing(tri, angle);
 const right = unit(cross(above, eye)), up = cross(eye, right);
 // Every corner as the page sees it: across, down and towards the eye; then scaled to fill the square but for a margin.
 const n = tri.length / 3, seen = new Float32Array(tri.length);
 let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
 for (let i = 0; i < n; i++) {
  const p: V3 = [tri[i * 3], tri[i * 3 + 1], tri[i * 3 + 2]], x = dot(p, right), y = -dot(p, up);
  seen[i * 3] = x; seen[i * 3 + 1] = y; seen[i * 3 + 2] = dot(p, eye);
  if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y;
 }
 const S = size * 2, scale = S * 0.86 / Math.max(x1 - x0, y1 - y0, 1e-9), ox = S / 2 - (x0 + x1) / 2 * scale, oy = S / 2 - (y0 + y1) / 2 * scale;
 const near = new Float32Array(S * S).fill(-Infinity), canvas = sheet(S), g = pen(canvas);
 const image = g.createImageData(S, S), ink = new Uint32Array(image.data.buffer).fill(0xffffffff), base = cadTones[tone].rgb;
 // Two lamps, a shine and a soft band, which is what makes a plain colour look like polished metal.
 const lamp = unit([-0.45, 0.65, 0.62]), fill = unit([0.7, 0.1, 0.55]), half = unit([lamp[0], lamp[1], lamp[2] + 1]);
 for (let t = 0; t < tri.length; t += 9) {
  // A large mesh takes seconds: the page gets a turn now and then.
  if (t % 1800000 === 0 && t) await breathe();
  const ax = seen[t] * scale + ox, ay = seen[t + 1] * scale + oy, az = seen[t + 2], bx = seen[t + 3] * scale + ox, by = seen[t + 4] * scale + oy, bz = seen[t + 5], cx = seen[t + 6] * scale + ox, cy = seen[t + 7] * scale + oy, cz = seen[t + 8];
  const area = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay);
  if (!area || !Number.isFinite(area)) continue;
  // Which way it faces, from its corners: the file's own normals are often missing or wrong. One turned away is seen from inside.
  let nx = (by - ay) * (cz - az) * scale - (bz - az) * scale * (cy - ay), ny = (bz - az) * scale * (cx - ax) - (bx - ax) * (cz - az) * scale, nz = area;
  const len = Math.hypot(nx, ny, nz) * (nz < 0 ? -1 : 1);
  nx /= len; ny /= -len; nz /= len;
  const lit = 0.3 + 0.62 * Math.max(0, nx * lamp[0] + ny * lamp[1] + nz * lamp[2]) + 0.2 * Math.max(0, nx * fill[0] + ny * fill[1] + nz * fill[2]) + 0.09 * Math.sin(ny * 5 + nx * 3);
  const shine = 190 * Math.max(0, nx * half[0] + ny * half[1] + nz * half[2]) ** 28;
  const c = (k: number) => Math.max(0, Math.min(255, Math.round(base[k] * lit + shine)));
  // A pixel as four bytes: red, green, blue and full cover, in the order every browser's machine keeps them.
  const colour = (255 << 24 | c(2) << 16 | c(1) << 8 | c(0)) >>> 0;
  const left = Math.max(0, Math.ceil(Math.min(ax, bx, cx) - 0.5)), to = Math.min(S - 1, Math.floor(Math.max(ax, bx, cx) - 0.5));
  const top = Math.max(0, Math.ceil(Math.min(ay, by, cy) - 0.5)), end = Math.min(S - 1, Math.floor(Math.max(ay, by, cy) - 0.5));
  for (let y = top; y <= end; y++) for (let x = left; x <= to; x++) {
   const px = x + 0.5, py = y + 0.5;
   const wb = ((px - ax) * (cy - ay) - (cx - ax) * (py - ay)) / area, wc = ((bx - ax) * (py - ay) - (px - ax) * (by - ay)) / area;
   if (wb < 0 || wc < 0 || wb + wc > 1) continue;
   const z = az + wb * (bz - az) + wc * (cz - az), at = y * S + x;
   if (z > near[at]) { near[at] = z; ink[at] = colour; }
  }
 }
 g.putImageData(image, 0, 0);
 const small = sheet(size), s = pen(small);
 s.imageSmoothingQuality = 'high'; s.drawImage(canvas, 0, 0, size, size);
 const blob = 'convertToBlob' in small ? await small.convertToBlob({ type: 'image/jpeg', quality: 0.92 }) : await new Promise<Blob | null>(done => small.toBlob(done, 'image/jpeg', 0.92));
 if (!blob) throw new Error('This browser could not draw the picture.');
 return blob;
}

/** Draws the same triangles from the first so many of cadAngles, one picture after another. */
export async function drawAngles(tri: Float32Array, tone: CadTone, size: number, angles: number): Promise<Blob[]> {
 const out: Blob[] = [];
 for (const angle of cadAngles.slice(0, angles)) out.push(await drawMesh(tri, tone, size, angle));
 return out;
}
