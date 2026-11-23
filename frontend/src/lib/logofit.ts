// How the business's logo sits in its box on printouts (Settings → Business → Logo; the API's LogoFit). The box is size mm
// high on A4 (scaled with the page) and at most 1.7 times as wide. Its shape is the image's own, square or wide (1.7 : 1);
// zoom enlarges the image in it, and x and y say which part shows: 0 the left or top edge, 0.5 the middle, 1 the right or
// bottom edge. The PDF (pdf.ts) and the preview in Settings both draw from logoRegion, so what Settings shows is what prints.
export type LogoShape = '' | 'square' | 'wide';
export interface LogoFit { size?: number; shape?: LogoShape; zoom?: number; x: number; y: number }
export interface Fit { size: number; shape: LogoShape; zoom: number; x: number; y: number }

/** The widest the box gets, as times its height (34 × 20 mm on A4). */
export const logoBoxRatio = 1.7;
export const logoSizes = { min: 10, max: 30, base: 20 };
export const logoShapes: [LogoShape, string][] = [['', 'Its own shape'], ['square', 'Square'], ['wide', 'Wide']];

/** A saved framing with its defaults filled in: 20 mm high, the image's own shape, the whole image, in the middle. */
export const fitOf = (f?: LogoFit | null): Fit => ({ size: f?.size || logoSizes.base, shape: f?.shape ?? '', zoom: f?.zoom || 1, x: f?.x ?? 0.5, y: f?.y ?? 0.5 });

/** The part of a w × h image that prints, in its pixels. At zoom 1 it holds the whole image; where it reaches past the
 * image's edges the box is white there. */
export function logoRegion(f: Fit, w: number, h: number) {
  const aspect = f.shape === 'square' ? 1 : f.shape === 'wide' ? logoBoxRatio : w / h;
  const rw = (w / h > aspect ? w : h * aspect) / f.zoom, rh = rw / aspect;
  return { x: (w - rw) * f.x, y: (h - rh) * f.y, w: rw, h: rh };
}

/** The box on paper in mm, [width, height], for a framed image of this aspect (width ÷ height); s scales it with the page. */
export function logoBox(f: Fit, aspect: number, s = 1): [number, number] {
  const h = f.size * s, w = Math.min(h * logoBoxRatio, h * aspect);
  return [w, w / aspect];
}

/** How much of the image prints, from 0 to 1. */
export function logoShown(f: Fit, w: number, h: number) {
  const r = logoRegion(f, w, h);
  const iw = Math.max(0, Math.min(w, r.x + r.w) - Math.max(0, r.x)), ih = Math.max(0, Math.min(h, r.y + r.h) - Math.max(0, r.y));
  return (iw * ih) / (w * h);
}

/** The framing to save: undefined when it is the default, so the API keeps none. */
export function savedFit(f: Fit): LogoFit | undefined {
  const r = (v: number, p: number) => Math.round(v * 10 ** p) / 10 ** p;
  const out: LogoFit = { size: r(f.size, 1), shape: f.shape, zoom: r(f.zoom, 2), x: r(f.x, 3), y: r(f.y, 3) };
  return out.size === logoSizes.base && !out.shape && out.zoom === 1 && out.x === 0.5 && out.y === 0.5 ? undefined : out;
}
