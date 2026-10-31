import { api } from './api';
import type { ERPRecord } from './types';
// Scanning with a second device: a page shows a pairing QR code "annexprime:pair:<channel>:<doc|rack>:<label>".
// The phone's Scanner page reads it, then sends each product (or rack line) it scans to that channel;
// the API passes it through Redis to the page, which receives it as a server-sent event.
// A paired phone also sends its device ID alone every 20 seconds, so the page can count the phones connected to it.
export interface Scan { productId: string; rackId: string; touchBps: number; by?: string; device?: string; bye?: boolean }
export type PairTarget = 'doc' | 'rack';
export const pairCode = (channel: string, target: PairTarget, label: string) => `annexprime:pair:${channel}:${target}:${label}`;
export function readPair(code: string) {
 const m = /^annexprime:pair:([0-9a-f-]{36}):(doc|rack):(.*)$/s.exec(code);
 return m ? { channel: m[1], target: m[2] as PairTarget, label: m[3] } : undefined;
}
// A scanned code is a product or a rack: its QR code or code, or "annexprime:v1:<company>:<id>" on old labels.
export function findCode(code: string, records: ERPRecord[]) {
 const old = /^annexprime:v1:[^:]+:(.+)$/.exec(code)?.[1];
 return records.find(r => (r.kind === 'products' || r.kind === 'racks') && (old ? r.id === old : r.qrCode === code || r.code === code));
}
export const sendScan = (channel: string, scan: Partial<Scan>) => api(`/scan/${channel}`, 'POST', scan);
// Listens until the returned function is called; the browser reconnects a dropped stream by itself.
export function listenScans(channel: string, onscan: (s: Scan) => void, onstate: (connected: boolean) => void) {
 const events = new EventSource(`/api/scan/${channel}/events`);
 events.onopen = () => onstate(true);
 events.onerror = () => onstate(false);
 events.onmessage = e => { try { onscan(JSON.parse(e.data)); } catch { /* not a scan */ } };
 return () => events.close();
}
