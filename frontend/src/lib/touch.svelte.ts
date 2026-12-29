// Touch: samples of an invoice's lines given to a touch place (an assay office, a refiner) to find their purity. The API's
// commodities/touch.rs says how an answer changes the bill, its stock and its rack; here are what it sends and takes, and the places,
// which the form, the bill's page and the Pending touch page all name.
import { api, type Reply } from './api';
import type { TouchTest } from './types';

/** gone: taken off the list, and still named on the samples it had. */
export interface TouchPlace { id: string; name: string; gone?: boolean }
/** A line of an invoice with samples: at is its place on the bill. */
export interface TouchLine { at: number; description: string; productId: string; weightMg: number; netWeightMg: number; fineMg: number; touchBps: number; stockTouchBps: number; rackName: string; tests: TouchTest[] }
export interface TouchBill { id: string; code: string; date: string; type: string; status: string; metal: string; customerId: string; customerName: string; afterTouch: boolean; waiting: number; accepted: boolean; lines: TouchLine[] }
export interface TouchList { bills: TouchBill[]; places: TouchPlace[]; next: string }
/** What came of one sample. touchBps left out changes only its photos and note, 0 closes it without a touch, undo takes its answer back. */
export interface TouchAnswer { invoiceId: string; testId: string; touchBps?: number; done?: string; note?: string; images?: string[]; undo?: boolean }
/** words: what else happened, for the person to read; confirmed: the invoices that were waiting for this and are confirmed now. */
export interface TouchResult { words: string[]; confirmed: string[]; failed: { invoiceId: string; error: string }[] }
/** Which touch a product takes that was given to several places. */
export type TouchPick = 'avg' | 'low' | 'high' | 'last';
export const touchPicks: [TouchPick, string][] = [['avg', 'Average'], ['low', 'Lowest'], ['high', 'Highest'], ['last', 'Last entered']];

let places = $state.raw<TouchPlace[]>([]);
let asked: Promise<void> | null = null;
export const touchPlaces = { get all() { return places; }, get open() { return places.filter(p => !p.gone); } };
/** The company's places, asked for once; again when another tab or person changed them. */
export function needPlaces(again = false) {
 if (asked && !again) return asked;
 const call: Promise<void> = api<Reply<TouchPlace[]>>('/touch/places').then(r => { if (asked === call) places = r.data ?? []; }, e => { if (asked === call) asked = null; throw e; });
 return asked = call;
}
/** What the Pending touch page's own answer says of the places. */
export function keepPlaces(list: TouchPlace[]) { places = list; asked ??= Promise.resolve(); }
/** Somebody else may sign in on this tab next. */
export function forgetPlaces() { asked = null; places = []; }
export const placeName = (id: string) => places.find(p => p.id === id)?.name ?? 'Touch place';
export async function savePlace(name: string, id = '') { const r = await api<Reply<TouchPlace>>(`/touch/places${id ? `/${id}` : ''}`, id ? 'PATCH' : 'POST', { name }); await needPlaces(true); return r; }
export async function deletePlace(p: TouchPlace) { const r = await api<Reply>(`/touch/places/${p.id}`, 'DELETE'); await needPlaces(true); return r; }
export const listTouch = async (state: 'waiting' | 'done', metal: string, after = '') => (await api<Reply<TouchList>>(`/touch?state=${state}&metal=${encodeURIComponent(metal)}${after ? `&after=${encodeURIComponent(after)}` : ''}`)).data;
export const saveTouches = (rows: TouchAnswer[], pick: TouchPick = 'avg', now = false) => api<Reply<TouchResult>>('/touch/results', 'POST', { rows, pick, now });
