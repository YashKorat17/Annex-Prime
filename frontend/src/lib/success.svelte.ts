// The success animation (SuccessBurst.svelte, drawn once in App.svelte): celebrate() plays it over the page for a moment,
// after a record is saved or an invoice issued. Each call bumps n, so two saves in a row play it twice.
export const success = $state({ n: 0, text: '' });
export function celebrate(text = 'Saved') { success.text = text; success.n++; }
