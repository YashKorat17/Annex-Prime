import { tick } from 'svelte';
// What the app shows while it waits: a small Apple-style spinner on the button that started a request, and a panel over the
// page while a PDF is made. Both work from one place: api.ts tells every request here (onButton), and pdf.ts every PDF
// (preparing), so no button or page does anything for it. app.css draws the spinner ([data-loading]).
const still = () => {};
let pressed: HTMLElement | null = null, pressedAt = 0;
const held = new WeakMap<HTMLElement, number>();
const press = (target: EventTarget | null | undefined) => {
 pressed = target instanceof Element ? target.closest<HTMLElement>('button[data-slot="button"]') : null;
 pressedAt = performance.now();
};
if (typeof document !== 'undefined') {
 document.addEventListener('click', e => press(e.target), true);
 // Enter in a form submits it through its button, which some browsers do with no click on it.
 document.addEventListener('submit', e => press((e as SubmitEvent).submitter), true);
}
// A request belongs to the button pressed just before it, or to one still waiting when it changes something (a save in
// several steps); what the app reloads by itself behind a save keeps no button waiting. Call the answer when it ends.
export function onButton(method: string): () => void {
 const b = pressed;
 if (!b || (performance.now() - pressedAt > 400 && !(held.get(b) && method !== 'GET'))) return still;
 held.set(b, (held.get(b) ?? 0) + 1);
 // A quick reply shows no spinner, which would only flicker.
 const show = setTimeout(() => b.setAttribute('data-loading', ''), 120);
 // The next step of the same press starts right after this one's reply, so the button waits a moment before it lets go.
 return () => setTimeout(() => {
  const n = (held.get(b) ?? 1) - 1;
  held.set(b, n);
  clearTimeout(show);
  if (!n) b.removeAttribute('data-loading');
 }, 60);
}
// pdf.making counts the PDFs being made; the panel (PreparingPDF.svelte) shows while there is one.
export const pdf = $state({ making: 0 });
// Drawing a PDF keeps the page busy to its end, so the panel gets its turn to appear first. A tab in the background draws
// nothing and has no frames to wait for.
const painted = async () => { await tick(); if (document.visibilityState === 'visible') await new Promise<void>(done => requestAnimationFrame(() => setTimeout(done))); };
export const preparing = <A extends unknown[], R>(make: (...args: A) => Promise<R>) => async (...args: A): Promise<R> => {
 const done = onButton('GET');
 pdf.making++;
 try { await painted(); return await make(...args); } finally { pdf.making--; done(); }
};
