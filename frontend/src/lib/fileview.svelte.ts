// How the files of a page are shown on this device: as tiles or as a list, and in which order (FileViewMenu.svelte). Each page
// (Storage, the CAD Designer) keeps its own in this browser.
export type Layout = 'tiles' | 'list';
export class FileView {
 layout = $state<Layout>('tiles');
 sort = $state('name');
 #key: string;
 /** sorts: the orders the page has; one kept from before that is gone falls back to the name. */
 constructor(page: string, layout: Layout, sorts: readonly (readonly [string, string])[]) {
  this.#key = `annex:files-${page}`; this.layout = layout;
  try {
   const had = JSON.parse(localStorage.getItem(this.#key) ?? '{}') as { layout?: string; sort?: string } | null;
   if (had?.layout === 'tiles' || had?.layout === 'list') this.layout = had.layout;
   if (sorts.some(([k]) => k === had?.sort)) this.sort = had!.sort!;
  } catch { /* no storage: this page alone */ }
 }
 set(to: { layout?: Layout; sort?: string }) {
  this.layout = to.layout ?? this.layout; this.sort = to.sort ?? this.sort;
  try { localStorage.setItem(this.#key, JSON.stringify({ layout: this.layout, sort: this.sort })); } catch { /* no storage */ }
 }
}
/** By name as people read it: "Ring 9" before "Ring 10", capitals or not. */
const names = new Intl.Collator('en', { numeric: true, sensitivity: 'base' });
export const byName = (a: { name: string }, b: { name: string }) => names.compare(a.name, b.name);
/** The largest first, then by name. */
export const largest = <T extends { name: string }>(of: (x: T) => number) => (a: T, b: T) => of(b) - of(a) || byName(a, b);
