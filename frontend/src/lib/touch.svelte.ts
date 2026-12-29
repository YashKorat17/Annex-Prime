// Purity: samples of an invoice's lines, and pieces on no invoice, given to a place (an assay office, a refiner) to find their purity.
// People read "purity" everywhere; the code, the API's addresses and what is stored call the same figure touch, as the app did before
// v2.14. The API's commodities/touch.rs says how an answer changes the bill, its stock and its rack; here are what it sends and takes, and
// the places, which the form, the bill's page and the Purity Counter all name.
import { api, type Reply } from './api';
import { invoiceSign, type Line, type TouchTest } from './types';

/** phone: the number it is called at. location: where it is. gone: taken off the list, and still named on the samples it had. */
export interface TouchPlace { id: string; name: string; phone?: string; location?: string; gone?: boolean }
/** A line of an invoice with samples: at is its place on the bill. */
export interface TouchLine { at: number; description: string; productId: string; weightMg: number; netWeightMg: number; fineMg: number; touchBps: number; stockTouchBps: number; stockPlusBps: number; rackName: string; tests: TouchTest[] }
/** own: a piece on no invoice, in the same shape: one line with one test, whose ID is the piece's own. With a product it is goods of the
 * company's stock; without one it is a customer's. */
export interface TouchBill { id: string; code: string; date: string; type: string; status: string; metal: string; customerId: string; customerName: string; afterTouch: boolean; waiting: number; accepted: boolean; own?: boolean; lines: TouchLine[] }
/** next and nextOwn: where the next page of each list starts, blank when there is none. */
export interface TouchList { bills: TouchBill[]; own: TouchBill[]; places: TouchPlace[]; next: string; nextOwn: string }
/** What came of one sample; a blank invoiceId is a piece's. touchBps left out changes only its photos and note, 0 closes it without a
 * purity, undo takes its answer back. stockBps: the purity stock keeps the goods at; left out, their points say it. */
export interface TouchAnswer { invoiceId: string; testId: string; touchBps?: number; stockBps?: number; done?: string; note?: string; images?: string[]; undo?: boolean }
/** words: what else happened, for the person to read; confirmed: the invoices that were waiting for this and are confirmed now. */
export interface TouchResult { words: string[]; confirmed: string[]; failed: { invoiceId: string; error: string }[] }
/** A piece on no invoice, as it is added: goods of the stock (productId, kept at fromBps now) or a customer's own (description); touchBps
 * when its purity is known already. */
export interface TouchPiece { metal: string; customerId?: string; productId?: string; fromBps?: number; description?: string; weightMg: number; test: Omit<TouchTest, 'id'>; touchBps?: number; stockBps?: number }
/** Which purity a product takes that was given to several places. */
export type TouchPick = 'avg' | 'low' | 'high' | 'last';
export const touchPicks: [TouchPick, string][] = [['avg', 'Average'], ['low', 'Lowest'], ['high', 'Highest'], ['last', 'Last entered']];

type Purities = Pick<Line, 'touchBps' | 'stockTouchBps' | 'stockPlusBps'>;
/** Points for stock: how far above (or below, minus) its purity stock keeps a line's goods. Where the purity is known, the line's two
 * purities say it; until then it is what was given with its samples. */
export const pointsOf = (l: Purities) => l.touchBps ? (l.stockTouchBps || l.touchBps) - l.touchBps : l.stockPlusBps ?? 0;
/** Mirrors the API's kept_at: the purity stock keeps a line's goods at once their samples found touch. */
export const keptAt = (l: Purities, touch: number) => !l.stockPlusBps && !l.touchBps && l.stockTouchBps ? l.stockTouchBps : touch + (l.stockPlusBps ?? 0);
/** Points as they are read: +0.50, −0.25. */
export const points = (bps: number) => `${bps < 0 ? '−' : '+'}${(Math.abs(bps) / 100).toFixed(2)}`;
/** Whether an answer also says what purity stock keeps the goods at: a product that came in, or goods of the stock itself. What went out
 * was taken from stock at a purity of its own already. */
export const keepsStock = (b: Pick<TouchBill, 'type' | 'own'>, l: Pick<TouchLine, 'productId'>) => !!l.productId && (!!b.own || invoiceSign[b.type] < 0);
/** Mirrors the API's answered: the purity a line's samples found once none of them is waited for (found holds undefined for one that is),
 * or at once; 0 while there is none. last: the one entered last. */
export function answered(found: (number | undefined)[], pick: TouchPick, atOnce: boolean, last?: number) {
 if (!atOnce && found.some(v => v === undefined)) return 0;
 const got = found.filter((v): v is number => !!v), n = got.length;
 if (!n) return 0;
 return pick === 'low' ? Math.min(...got) : pick === 'high' ? Math.max(...got) : pick === 'last' && last ? last : Math.floor((got.reduce((s, v) => s + v, 0) + Math.floor(n / 2)) / n);
}

let places = $state.raw<TouchPlace[]>([]);
let asked: Promise<void> | null = null;
export const touchPlaces = { get all() { return places; }, get open() { return places.filter(p => !p.gone); } };
/** The company's places, asked for once; again when another tab or person changed them. */
export function needPlaces(again = false) {
 if (asked && !again) return asked;
 const call: Promise<void> = api<Reply<TouchPlace[]>>('/touch/places').then(r => { if (asked === call) places = r.data ?? []; }, e => { if (asked === call) asked = null; throw e; });
 return asked = call;
}
/** What the Purity Counter's own answer says of the places. */
export function keepPlaces(list: TouchPlace[]) { places = list; asked ??= Promise.resolve(); }
/** Somebody else may sign in on this tab next. */
export function forgetPlaces() { asked = null; places = []; }
/** The place and the way chosen last stand ready the next time a sample is given, on an invoice or on the Purity Counter. */
const remember = 'annexprime-touch-give';
export const lastGiven = (): { place?: string; before?: boolean } => { try { return JSON.parse(localStorage.getItem(remember) ?? '{}') ?? {}; } catch { return {}; } };
export function keepGiven(v: { place: string; before?: boolean }) { try { localStorage.setItem(remember, JSON.stringify({ ...lastGiven(), ...v })); } catch { /* private mode */ } }
/** The address that calls a place. */
export const callPlace = (phone: string) => `tel:${phone.replace(/[^\d+]/g, '')}`;
export const placeName = (id: string) => places.find(p => p.id === id)?.name ?? 'Purity place';
export async function savePlace(p: { name: string; phone: string; location: string }, id = '') { const r = await api<Reply<TouchPlace>>(`/touch/places${id ? `/${id}` : ''}`, id ? 'PATCH' : 'POST', p); await needPlaces(true); return r; }
export async function deletePlace(p: TouchPlace) { const r = await api<Reply>(`/touch/places/${p.id}`, 'DELETE'); await needPlaces(true); return r; }
/** after and ownAfter: where to go on in each list; '-' leaves one out that has no more. */
export const listTouch = async (state: 'waiting' | 'done', metal: string, after = '', ownAfter = '') => (await api<Reply<TouchList>>(`/touch?${new URLSearchParams({ state, metal, ...(after ? { after } : {}), ...(ownAfter ? { ownAfter } : {}) })}`)).data;
export const saveTouches = (rows: TouchAnswer[], pick: TouchPick = 'avg', now = false) => api<Reply<TouchResult>>('/touch/results', 'POST', { rows, pick, now });
export const addPiece = (p: TouchPiece) => api<Reply<{ id: string }>>('/touch/pieces', 'POST', p);
export const removePiece = (id: string) => api<Reply>(`/touch/pieces/${id}`, 'DELETE');
