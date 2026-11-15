// The Instant Print window of a statement (PrintOptionsDialog.svelte, opened once in App.svelte). Settings → Printing may lay the
// company's sheet landscape for bills, while a statement is made for portrait, so a statement asks its page size, orientation,
// margins, copies on one page and number of copies before it goes to AnnexPrime Printing. What printed last is kept on this
// browser: the window opens on it with Print focused, so Enter prints at once.
import { untrack } from 'svelte';
import { pageSizes, printOf, type Company, type PrintOptions } from './types';

const key = 'annexprime-statement-print';
const clampCopies = (n: unknown) => Math.min(99, Math.max(1, Math.trunc(Number(n)) || 1));

/** What printed last on this browser; the first time: the company's page size and margins, portrait, one a page, one copy. */
export function savedPrintOptions(company: Company): PrintOptions {
  const p = untrack(() => printOf(company));
  try {
    const s = JSON.parse(localStorage.getItem(key) || 'null');
    if (s && typeof s === 'object') {
      const perPage = s.perPage === 2 ? 2 : 1;
      return { pageSize: pageSizes.includes(s.pageSize) ? s.pageSize : p.pageSize, orientation: perPage === 2 || s.orientation === 'landscape' ? 'landscape' : '',
        margin: s.margin === 'narrow' || s.margin === 'wide' ? s.margin : '', perPage, copies: clampCopies(s.copies) };
    }
  } catch { /* no storage */ }
  return { pageSize: p.pageSize, orientation: '', margin: p.margin ?? '', perPage: 1, copies: 1 };
}

// The question open now: whose statement, and where the answer goes.
interface Ask { company: Company; title: string; resolve: (o: PrintOptions | null) => void }
let ask = $state.raw<Ask | null>(null);
export const printAsk = { get current() { return ask; } };

/** Opens the window; answers with the choice when Print is pressed (kept for next time), or null when it is closed. */
export function askPrintOptions(company: Company, title: string): Promise<PrintOptions | null> {
  ask?.resolve(null);
  return new Promise(resolve => { ask = { company, title, resolve }; });
}

/** The window's answer: the choice to print with, or null (closed, nothing prints). */
export function answerPrintOptions(o: PrintOptions | null) {
  const a = ask;
  if (!a) return;
  ask = null;
  if (!o) { a.resolve(null); return; }
  const chosen: PrintOptions = { ...o, orientation: o.perPage === 2 ? 'landscape' : o.orientation, copies: clampCopies(o.copies) };
  try { localStorage.setItem(key, JSON.stringify(chosen)); } catch { /* no storage */ }
  a.resolve(chosen);
}
