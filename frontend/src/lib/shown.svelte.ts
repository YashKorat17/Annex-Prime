// Which of a list's two looks this screen shows (v2.20): cards on a phone, a table from a tablet on and on paper. Lists used to make
// both and hide one, which doubled the time they took to appear. Now a list makes the one that shows: {#if shown.cards} … {#if shown.table}.
// The breakpoint is Tailwind's md, as in the classes (md:hidden, hidden md:block print:block) these lists keep.
import { flushSync } from 'svelte';
import { MediaQuery } from 'svelte/reactivity';
const wide = new MediaQuery('(min-width: 768px)');
let printing = $state(false);
// A phone makes the table when it prints, before the browser lays the paper out.
addEventListener('beforeprint', () => flushSync(() => { printing = true; }));
addEventListener('afterprint', () => { printing = false; });
export const shown = {
 get cards() { return !wide.current; },
 get table() { return wide.current || printing; },
};
