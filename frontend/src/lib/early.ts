// The first replies the app waits for (v1.84), asked for by main.ts while the app's own code is still downloading, so from
// far away (India to a server in Europe) they arrive together instead of one round trip after another. api.ts takes each
// once, by its exact path, instead of asking again. This file stays tiny and imports nothing: it is in the first script.
const asked = new Map<string, { reply: Promise<Response>; at: number }>();
export const sessionHintKey = 'anx_signed';
// The metal this tab works in (workspace.svelte.ts), and the one Overview opens in when the tab has chosen none. The second
// is kept once Overview has loaded, so it also says that this person may open it.
export const metalKey = 'annexprime-metal';
export const homeMetalKey = 'annexprime-home-metal';
export function askEarly(path: string) {
 const reply = fetch(`/api${path}`, { credentials: 'same-origin' });
 // One that fails is asked for again by whoever needs it; nobody may have taken it by then.
 reply.catch(() => {});
 asked.set(path, { reply, at: Date.now() });
}
// A reply left waiting too long may be out of date: it is asked for again.
export function takeEarly(path: string) { const a = asked.get(path); asked.delete(path); return a && Date.now() - a.at < 15_000 ? a.reply : undefined; }
export function keepHomeMetal(metal: string) { try { if (!sessionStorage.getItem(metalKey) || !localStorage.getItem(homeMetalKey)) localStorage.setItem(homeMetalKey, metal); } catch { /* no storage: nothing is asked early */ } }
