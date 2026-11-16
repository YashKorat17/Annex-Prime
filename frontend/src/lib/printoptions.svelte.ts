// The Instant Print window of a statement (PrintOptionsDialog.svelte, opened once in App.svelte). It opens on the statements' sheet
// from Settings → Printing → Statements (A4 portrait unless changed there), never the bills', and asks page size, orientation,
// margins, copies on one page and number of copies before the statement goes to AnnexPrime Printing. A change here is for this
// print only; the number of copies is kept on this browser. Print has focus, so Enter prints at once.
import { untrack } from 'svelte';
import { statementPrintOf, statementTextOf, type Company, type PrintOptions } from './types';

const key = 'annexprime-statement-print';
const clampCopies = (n: unknown) => Math.min(99, Math.max(1, Math.trunc(Number(n)) || 1));

/** The statements' sheet and text size from Settings, with the number of copies printed last on this browser (first time: one). */
export function savedPrintOptions(company: Company): PrintOptions {
  const sheet = untrack(() => ({ ...statementPrintOf(company), textSize: statementTextOf(company) || 'normal' as const }));
  let copies = 1;
  try { copies = clampCopies(JSON.parse(localStorage.getItem(key) || 'null')?.copies); } catch { /* no storage */ }
  return { ...sheet, copies };
}

// The question open now: whose statement, and where the answer goes.
interface Ask { company: Company; title: string; resolve: (o: PrintOptions | null) => void }
let ask = $state.raw<Ask | null>(null);
export const printAsk = { get current() { return ask; } };

/** Opens the window; answers with the choice when Print is pressed, or null when it is closed. */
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
  try { localStorage.setItem(key, JSON.stringify({ copies: chosen.copies })); } catch { /* no storage */ }
  a.resolve(chosen);
}
