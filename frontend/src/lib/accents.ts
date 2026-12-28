// The colours a printed page, a brochure and a link can take. In a file of its own, so a link's page (/catalog) has them without the app's code.
export type PrintAccent = ''|'blue'|'green'|'maroon'|'gold'|'purple';
// Each accent as RGB for the PDF and as a swatch on screen; blank is black.
export const printAccents: Record<PrintAccent, { label: string; rgb: [number, number, number] }> = { '': { label:'Black', rgb:[23,23,23] }, blue: { label:'Blue', rgb:[29,78,216] }, green: { label:'Green', rgb:[21,128,61] }, maroon: { label:'Maroon', rgb:[136,19,55] }, gold: { label:'Gold', rgb:[161,98,7] }, purple: { label:'Purple', rgb:[109,40,217] } };
// The same colours on a link's page, where they are its buttons: the one a link has when none was chosen is blue, not black, and
// each is bright enough to say that it is pressed.
export const linkAccents: Record<PrintAccent, { label: string; rgb: [number, number, number] }> = { '': { label:'Blue', rgb:[0,113,227] }, blue: { label:'Blue', rgb:[0,113,227] }, green: { label:'Green', rgb:[21,128,61] }, maroon: { label:'Maroon', rgb:[136,19,55] }, gold: { label:'Gold', rgb:[161,98,7] }, purple: { label:'Purple', rgb:[109,40,217] } };
