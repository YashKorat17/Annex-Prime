import { api } from './api';
import type { ERPRecord } from './types';
// Scanning with a second device: a page shows a pairing QR code "annexprime:pair:<channel>:<doc|rack>:<label>".
// The phone's Scanner page reads it, then sends each product (or rack line) it scans to that channel;
// the API passes it through Redis to the page, which receives it as a server-sent event.
// A paired phone also sends its device ID alone every 20 seconds, so the page can count the phones connected to it.
// weightMg and pieces come from a product's label code (labelCode): a weighed label carries its net weight, a box label its pieces.
// tag: the label's own ID (*N), so one label goes on a bill once.
export interface Scan { productId: string; rackId: string; touchBps: number; grossMg?: number; bagMg?: number; weightMg?: number; pieces?: number; tag?: string; rangeId?: string; by?: string; device?: string; bye?: boolean }
export type PairTarget = 'doc' | 'rack';
export const pairCode = (channel: string, target: PairTarget, label: string) => `annexprime:pair:${channel}:${target}:${label}`;
export function readPair(code: string) {
 const m = /^annexprime:pair:([0-9a-f-]{36}):(doc|rack):(.*)$/s.exec(code);
 return m ? { channel: m[1], target: m[2] as PairTarget, label: m[3] } : undefined;
}
// A scanned code is a product or a rack: its QR code or code, or "annexprime:v1:<company>:<id>" on old labels. A product's label
// (Generate barcodes on its page) adds to its code what it holds, nothing of it stored: *T touch %, *W net weight in grams, *Q pieces,
// and *N the label's own ID (a weighed piece's, so it goes on a bill once), such as PRD-0007*T91.6*W12.345*N7K2QXA for a weighed piece,
// or PRD-0007*Q12 for a box of 12.
export interface LabelCode { base: string; touchBps: number; grossMg: number; bagMg: number; weightMg: number; pieces: number; tag: string; rangeId: string }
const labelParts = /^(?:\*[TWQGB]\d+(?:\.\d+)?|\*N[A-Z0-9]{4,12}|\*R[A-Za-z0-9_-]{1,64})+$/;
export function readLabelCode(text: string): LabelCode {
 const code = text.trim(), at = code.search(/\*(?:[TWQGB]\d|N[A-Z0-9]|R[A-Za-z0-9_-])/);
 const none = { base: code, touchBps: 0, grossMg: 0, bagMg: 0, weightMg: 0, pieces: 0, tag: '', rangeId: '' };
 if (at < 1 || !labelParts.test(code.slice(at))) return none;
 const out = { ...none, base: code.slice(0, at) };
 for (const [, key, value] of code.slice(at).matchAll(/\*([TWQGB])(\d+(?:\.\d+)?)/g)) {
  const n = Number(value);
  if (key === 'T') out.touchBps = Math.round(n * 100);
  else if (key === 'G') out.grossMg = Math.round(n * 1000);
  else if (key === 'B') out.bagMg = Math.round(n * 1000);
  else if (key === 'W') out.weightMg = Math.round(n * 1000);
  else out.pieces = Math.round(n);
 }
 out.tag = /\*N([A-Z0-9]{4,12})/.exec(code.slice(at))?.[1] ?? '';
 out.rangeId = /\*R([A-Za-z0-9_-]{1,64})/.exec(code.slice(at))?.[1] ?? '';
 return out.touchBps > 10000 ? none : out;
}
export function labelCode(code: string, parts: { touchBps?: number; grossMg?: number; bagMg?: number; weightMg?: number; pieces?: number; tag?: string; rangeId?: string }) {
 const num = (n: number, d: number) => String(Number(n.toFixed(d)));
 const hasGross = !!(parts.grossMg && (parts.bagMg || parts.grossMg !== parts.weightMg));
 return code + (parts.touchBps ? `*T${num(parts.touchBps / 100, 2)}` : '') + (hasGross ? `*G${num(parts.grossMg! / 1000, 3)}` : '') + (parts.bagMg ? `*B${num(parts.bagMg / 1000, 3)}` : '') + (parts.weightMg ? `*W${num(parts.weightMg / 1000, 3)}` : '') + (parts.pieces ? `*Q${Math.round(parts.pieces)}` : '') + (parts.tag ? `*N${parts.tag}` : '') + (parts.rangeId ? `*R${parts.rangeId}` : '');
}
// A new label's ID: 7 capital letters and digits (no 0, O, 1 or I), random, so two labels never share one.
export function newLabelTag() {
 const abc = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789', bytes = crypto.getRandomValues(new Uint8Array(7));
 return Array.from(bytes, b => abc[b % abc.length]).join('');
}
// The code as it is goes first. Else small and capital letters are one, as on the server: a scanner turns them round while Caps Lock is on.
const byCode = (code: string, records: ERPRecord[]) => {
 const old = /^annexprime:v1:[^:]+:(.+)$/.exec(code)?.[1], low = code.toLowerCase();
 const find = (is: (r: ERPRecord) => boolean) => records.find(r => (r.kind === 'products' || r.kind === 'racks') && is(r));
 return old ? find(r => r.id === old) : find(r => r.qrCode === code || r.code === code) ?? find(r => r.qrCode?.toLowerCase() === low || r.code?.toLowerCase() === low);
};
// The record a code is and what its label says, if it is a label: the code as it is first, else the code before the label's parts.
export function findLabel(code: string, records: ERPRecord[]): ({ record: ERPRecord } & Omit<LabelCode, 'base'>) | undefined {
 const whole = byCode(code, records);
 if (whole) return { record: whole, touchBps: 0, grossMg: 0, bagMg: 0, weightMg: 0, pieces: 0, tag: '', rangeId: '' };
 const l = readLabelCode(code), record = l.base !== code ? byCode(l.base, records) : undefined;
 return record?.kind === 'products' ? { record, touchBps: l.touchBps, grossMg: l.grossMg, bagMg: l.bagMg, weightMg: l.weightMg, pieces: l.pieces, tag: l.tag, rangeId: l.rangeId } : undefined;
}
export const sendScan = (channel: string, scan: Partial<Scan>) => api(`/scan/${channel}`, 'POST', scan);
// The page that showed the pairing code closed (or stopped listening): its link ends for good, and a phone still paired to it is told.
export const endScans = (channel: string) => void api(`/scan/${channel}`, 'POST', { end: true }).catch(() => { /* the phone lets go by itself once nobody listens */ });
// Listens until the returned function is called; the browser reconnects a dropped stream by itself.
export function listenScans(channel: string, onscan: (s: Scan) => void, onstate: (connected: boolean) => void) {
 const events = new EventSource(`/api/scan/${channel}/events`);
 events.onopen = () => onstate(true);
 events.onerror = () => onstate(false);
 events.onmessage = e => { try { onscan(JSON.parse(e.data)); } catch { /* not a scan */ } };
 return () => events.close();
}
