import { toast } from 'svelte-sonner';
import { normalize, rateRupees, type ERPRecord, type Metal, type WorkTemplate } from './types';
import type { WorkspaceStore } from './workspace.svelte';
// What the form of a work reads of the works, products and customers there are (v2.27). The server works it out (work_form.rs), so opening
// a work downloads none of these lists: the figures a new work is filled in with, what is suggested while it is typed, the products with
// a step still to finish, and the steps of the product the work is on. The employees, a short list, are in the store whole, and the
// products its rows are picked from come through BillLists.

/** What stays the same from a work to the next one on its template. Rates here are in paise, with a tenth where they have a third decimal
 * (₹4.252 is 425.2). */
export interface Figures { templateId: string; ratePaise: number; name: string; pieceRows: { name: string; ratePaise: number }[] }
// rates and tips are by template, and by type for a work on no template. own: the employee's own, not what others are paid.
interface Hints { rates: Record<string, number[]>; tips: Record<string, { ratePaise: number; own: boolean }[]>; pieces: number[]; named: Record<string, number>; names: string[] }
/** A product with a step still to finish, and how many of its steps are done. */
export interface StepProduct { id: string; code: string; name: string; done: number; total: number }
/** A product with its steps and what the form says of them: the names of who they are for; of each step, how many other works it has and
 * whether one of them carries its one price already; and the last price of their own each customer was given for a piece row, by its name
 * in small letters, in paise, with a tenth where it has a third decimal (rateRupees reads it). */
export interface Steps { product: ERPRecord; customers: Record<string, string>; works: Record<string, { others: number; carried: boolean }>; prices: Record<string, Record<string, number>> }

const none: Hints = { rates: {}, tips: {}, pieces: [], named: {}, names: [] };
// A name somebody typed may be a word every object knows ("constructor"), so only what the server sent counts.
const of = <T>(all: Record<string, T> | undefined, key: string): T | undefined => all && Object.hasOwn(all, key) ? all[key] : undefined;
/** The last price of their own a customer was given for a piece row of this name. */
export const priceOf = (prices: Record<string, number> | undefined, name: string) => of(prices, name.trim().toLowerCase());
// Between two rounds of asking again, and before a question that failed is asked once more, in milliseconds.
const pause = 2000;
const wait = (ms: number) => new Promise(r => setTimeout(r, ms));
// A server that starts again is back within seconds, so a question is asked three times; a refusal once.
async function thrice<T>(ask: () => Promise<T>): Promise<T> {
 for (let tries = 3; ; await wait(pause)) try { return await ask(); } catch (e) { const status = (e as { status?: number }).status; if (!--tries || status && status < 500) throw e; }
}

export class WorkForm {
 private store: WorkspaceStore;
 private metal: Metal;
 // The work being edited: it is none of the works before it.
 private except: string;
 private lasts = $state.raw<{ own: Record<string, Figures[]>; any: Record<string, Figures> }>();
 private hints = $state.raw<Hints>(none);
 /** The products with a step still to finish, the newest first; listed says that they are here. */
 products = $state.raw<StepProduct[]>([]);
 listed = $state(false);
 // The steps of the products chosen in this form, by product; null for one that is gone or not open to this person.
 private steps = $state.raw<ReadonlyMap<string, Steps | null>>(new Map());
 private reading = new Map<string, Promise<void>>();
 private employee = '';
 private product = '';
 private filling: Promise<void>;

 constructor(store: WorkspaceStore, metal: Metal, except: string) {
  this.store = store; this.metal = metal; this.except = except;
  // An edit keeps the figures it was saved with, so it asks for no others.
  if (except) { this.lasts = { own: {}, any: {} }; this.filling = Promise.resolve(); }
  // Without them the form still takes a work: its figures are typed.
  else this.filling = thrice(() => this.readLasts()).catch(() => { this.lasts = { own: {}, any: {} }; });
  const known = store.knownAnswer<StepProduct[]>(this.path('steps'));
  if (known) { this.products = known; this.listed = true; }
  void thrice(() => this.readProducts()).catch(e => { toast.error((e as Error).message); });
 }
 private path(what: string, more: Record<string, string> = {}) { return `/page/works/${what}?${new URLSearchParams({ metal: this.metal, ...more })}`; }
 private async readLasts() { this.lasts = await this.store.answerOf(this.path('last')); }
 private async readProducts() { this.products = await this.store.answerOf(this.path('steps')); this.listed = true; }
 private hintsPath(employee: string) { return this.path('hints', { customer: employee, except: this.except }); }
 private async readHints() {
  const employee = this.employee, hints = await this.store.answerOf<Hints>(this.hintsPath(employee));
  if (employee === this.employee) this.hints = hints;
 }
 // Two that ask for one product's steps at once share the answer.
 private readSteps(product: string): Promise<void> {
  const same = this.reading.get(product);
  if (same) return same;
  const run = thrice(() => this.store.answerOf<Steps | null>(this.path('steps', { product, except: this.except })))
   .then(s => { this.steps = new Map(this.steps).set(product, s && { ...s, product: normalize(s.product) }); }).finally(() => this.reading.delete(product));
  this.reading.set(product, run);
  return run;
 }

 /** The employee of the work: what is suggested puts theirs first. Until the answer is here the works of everyone suggest, as when none is
  * chosen, and never those of the employee chosen before. */
 by(employee: string) {
  this.employee = employee;
  this.hints = this.store.knownAnswer<Hints>(this.hintsPath(employee)) ?? this.store.knownAnswer<Hints>(this.hintsPath('')) ?? none;
  void thrice(() => this.readHints()).catch(() => {/* the rates are typed */});
 }
 /** The product the work is put on, whose steps are then asked for. */
 on(product: string) {
  this.product = product;
  if (product && !this.steps.has(product)) void this.readSteps(product).catch(e => { toast.error((e as Error).message); });
 }
 /** The steps of a product: undefined while they are on their way, null when it is gone or not open to this person. */
 stepsOf(product: string) { return this.steps.get(product); }
 /** Whether the last figures, and the steps of the product the work is on, are here. */
 has(product: string) { return !!this.lasts && (!product || this.steps.has(product)); }
 /** Answers once has does. */
 async need(product: string) { await Promise.all([this.filling, product && !this.steps.has(product) ? this.readSteps(product) : undefined]); }

 /** The last figures on a template: the employee's own, else anyone's, so its rate fills in before the employee has worked on it. */
 last(template: string, employee: string) { return of(this.lasts?.own, employee)?.find(f => f.templateId === template) ?? of(this.lasts?.any, template); }
 /** The template of an employee's latest work, of those among these. */
 latest(employee: string, among: WorkTemplate[]) { return of(this.lasts?.own, employee)?.find(f => among.some(t => t.id === f.templateId))?.templateId; }
 /** The last rates of a template (or type), in rupees, and those to tap. */
 rates(key: string) { return (of(this.hints.rates, key) ?? []).map(r => rateRupees(r)); }
 tips(key: string) { return (of(this.hints.tips, key) ?? []).map(t => ({ rate: rateRupees(t.ratePaise), own: t.own })); }
 /** The last rates of a piece, and what a piece of this name was last paid, in rupees. */
 get pieceRates() { return this.hints.pieces.map(r => rateRupees(r)); }
 pieceRate(name: string) { const r = of(this.hints.named, name.trim().toLowerCase()); return r ? rateRupees(r) : undefined; }
 get names() { return this.hints.names; }

 /** After every catch-up of the store: a work saved elsewhere, a step added or finished. The server says so when nothing changed. One round
  * at a time; what changes during one is covered by one more after a pause. */
 async again() {
  this.more = true;
  if (this.round) return;
  this.round = true;
  while (this.more) {
   this.more = false;
   const product = this.product;
   // Steps already on their way may be from before the change: they are asked for once more after that.
   const steps = async () => { await this.reading.get(product)?.catch(() => {/* asked again now */}); await this.readSteps(product); };
   await Promise.allSettled([this.readProducts(), this.readHints(), this.except ? undefined : this.readLasts(), product ? steps() : undefined]);
   await wait(pause);
  }
  this.round = false;
 }
 private round = false;
 private more = false;
}
