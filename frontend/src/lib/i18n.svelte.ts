// The app in English, Hindi or Gujarati, chosen per device (localStorage). Pages are written in English; in Hindi or Gujarati
// this module turns what a page shows into that language as the page draws it: every text, placeholder, tooltip and
// aria-label (a MutationObserver on the document, run before the browser paints), from a dictionary of the app's own words
// and the API's messages (i18n/hi.json, i18n/gu.json, loaded only when chosen). It never touches what people typed (inputs,
// text areas), anything marked translate="no" or class "notranslate", or code. Numbers keep their digits. Printed and PDF
// documents stay in English.
//
// A dictionary maps the English text, its spaces collapsed, to the translation. "{0}", "{1}"… stand for numbers or words that
// change ("Showing {0} of {1}"): a text matches with its numbers in their place, or, when the words around them are long
// enough to be the app's own, with any text there.
//
// New words on a page show in English until their text is added, as the key, to both i18n/hi.json and i18n/gu.json
// (an API message too: the toast shows the API's own English).
import hi from './i18n/hi.json?url';
import gu from './i18n/gu.json?url';

export type Lang = 'en' | 'hi' | 'gu';
export const languages: { code: Lang; name: string; english: string }[] = [
 { code: 'en', name: 'English', english: 'English' },
 { code: 'hi', name: 'हिन्दी', english: 'Hindi' },
 { code: 'gu', name: 'ગુજરાતી', english: 'Gujarati' },
];
const storageKey = 'annexprime_lang';
const savedLang = (): Lang => { try { const v = localStorage.getItem(storageKey); return v === 'hi' || v === 'gu' ? v : 'en'; } catch { return 'en'; } };

/** The language shown: lang.code. Change it with setLang. */
export const lang = $state<{ code: Lang; loading: boolean }>({ code: 'en', loading: false });

type Dict = Record<string, string>;
// A dictionary is fetched as the data it is, not imported: over half a megabyte each, a browser reads one as JSON much
// quicker than as a script.
const files: Record<Exclude<Lang, 'en'>, string> = { hi, gu };
async function dictionary(code: Exclude<Lang, 'en'>): Promise<Dict> {
 const r = await fetch(files[code]);
 if (!r.ok) throw new Error('The words of this language did not load; reload the page and try again');
 return r.json();
}

// strong: the words around the changing parts are long enough to be the app's own, so any text may fill them; a weak
// template ("New {0}", "{0} sales") is used only when what fills it is itself a word of the dictionary ("New invoice").
interface Template { pre: string; post: string; mid: string[]; re: RegExp; out: string; strong: boolean }
let words: Map<string, string> | null = null;
let templates: Template[] = [];
let months: string[] = [];
const misses = new Set<string>();
const hits = new Map<string, string>();

const norm = (s: string) => s.replace(/\s+/g, ' ').trim();
const number = /\d[\d,]*(?:\.\d+)?/g;
const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const monthNames = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const monthWords: Record<Exclude<Lang, 'en'>, string[]> = {
 hi: ['जन॰', 'फ़र॰', 'मार्च', 'अप्रैल', 'मई', 'जून', 'जुल॰', 'अग॰', 'सित॰', 'अक्टू॰', 'नव॰', 'दिस॰'],
 gu: ['જાન્યુ', 'ફેબ્રુ', 'માર્ચ', 'એપ્રિલ', 'મે', 'જૂન', 'જુલાઈ', 'ઑગસ્ટ', 'સપ્ટે', 'ઑક્ટો', 'નવે', 'ડિસે'],
};
const dated = /\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)(?:[a-z]{0,6})\b/g;

let stop = '.';

function load(dict: Dict, code: Exclude<Lang, 'en'>) {
 words = new Map();
 templates = [];
 for (const [en, out] of Object.entries(dict)) {
  if (!out) continue;
  const key = norm(en);
  words.set(key, out);
  // "· registered first" also stands alone once a line is split at its dots (see lookup)
  if (key.startsWith('· ') && out.startsWith('· ') && !words.has(key.slice(2))) words.set(key.slice(2), out.slice(2));
  if (!/\{\d+\}/.test(key)) continue;
  const fixed = key.replace(/\{\d+\}/g, ' ');
  if (!/[A-Za-z]{2}/.test(fixed)) continue;
  const strong = fixed.replace(/[^A-Za-z]/g, '').length >= 6 && /[A-Za-z]{4}/.test(fixed);
  const parts = key.split(/\{(\d+)\}/);
  let source = '^';
  const order: number[] = [];
  // Two changing parts side by side ("by {0}{1}.") cannot both be lazy: the first takes a run of words up to a
  // comma or a stop ("amount"), the second the rest (", before tax").
  parts.forEach((p, i) => { if (i % 2) { source += parts[i + 1] === '' && i + 2 < parts.length ? '([^,;:.·()]{0,80})' : '(.*?)'; order.push(+p); } else source += escape(p); });
  const pre = parts[0], post = parts[parts.length - 1];
  const re = new RegExp(source + '$', 's');
  // the translation's {n} refer to the English's {n}; remember which group holds each
  const out2 = out.replace(/\{(\d+)\}/g, (_, n) => `{${order.indexOf(+n)}}`);
  templates.push({ pre, post, mid: parts.filter((p, i) => i % 2 === 0 && i > 0 && i < parts.length - 1 && p), re, out: out2, strong });
 }
 templates.sort((a, b) => b.pre.length + b.post.length - (a.pre.length + a.post.length));
 months = monthWords[code];
 stop = code === 'hi' ? '।' : '.';
 misses.clear();
 hits.clear();
}

/** A word of the dictionary as it stands, or with a capital first letter ("gold", "invoice" are written lower case in sentences). */
function word(w: string): string | undefined {
 const exact = words!.get(w);
 if (exact !== undefined || !/^[a-z]/.test(w)) return exact;
 return words!.get(w[0].toUpperCase() + w.slice(1));
}

/** A changing part of a template: a number or a record's code (CUS-7D48F0B8) stays, else a word or (one level down) a
 *  phrase the dictionary knows. */
function fill(v: string, depth: number): string | undefined {
 const w = v.trim();
 if (!w || /^[\d.,₹%+−-]+$/.test(w) || /^[A-Z0-9][A-Z0-9_-]*\d[A-Z0-9_-]*$/.test(w)) return v;
 const tw = word(w) ?? (depth < 2 && w.length > 2 ? lookup(w, depth + 1) : undefined);
 return tw === undefined ? undefined : v.replace(w, tw);
}

function lookup(key: string, depth = 0): string | undefined {
 const exact = word(key);
 if (exact !== undefined) return exact;
 const known = hits.get(key);
 if (known !== undefined) return known;
 if (misses.has(key)) return undefined;
 const out = find(key, depth);
 if (out === undefined) { if (misses.size > 20000) misses.clear(); misses.add(key); return undefined; }
 if (hits.size > 20000) hits.clear();
 hits.set(key, out);
 return out;
}

/** The template's fixed words are all in the text, in their order. Without them its pattern would try every way of sharing the text out
 *  among its changing parts before giving up, and a text somebody made for that (a report sent in by a stranger) holds the page for minutes. */
function inOrder(key: string, t: Template): boolean {
 let at = t.pre.length;
 for (const m of t.mid) { const i = key.indexOf(m, at); if (i < 0) return false; at = i + m.length; }
 return at <= key.length - t.post.length;
}

function find(key: string, depth: number): string | undefined {
 let out: string | undefined;
 // numbers in their places: "Showing 1 of 30" is "Showing {0} of {1}"
 const nums: string[] = [];
 const shape = key.replace(number, (m) => `{${nums.push(m) - 1}}`);
 if (nums.length) {
  const t = words!.get(shape);
  if (t !== undefined) out = t.replace(/\{(\d+)\}/g, (m, n) => nums[+n] ?? m);
 }
 if (out === undefined) {
  // The most specific template first; a weak one only when each part that changes is a number or a word it knows.
  for (const t of templates) {
   if (key.length < t.pre.length + t.post.length || !key.startsWith(t.pre) || !key.endsWith(t.post) || !inOrder(key, t)) continue;
   const m = t.re.exec(key);
   if (!m) continue;
   const fills = m.slice(1).map((v) => fill(v, depth));
   if (!t.strong && fills.some((f) => f === undefined)) continue;
   // A part left in English that runs on in lower-case words is the rest of a sentence, not a name or a value: the
   // template caught too much ("Default{0}" in "Default rates for profit"), and half a translation reads worse than none.
   if (m.slice(1).some((v, i) => fills[i] === undefined && /\b[a-z]{2,}\s+[a-z]{2,}\b/.test(v))) continue;
   out = t.out.replace(/\{(\d+)\}/g, (all, n) => { const v = m[+n + 1]; return v === undefined ? all : fills[+n] ?? v; });
   break;
  }
 }
 if (out === undefined && /\d/.test(key)) {
  // a date: "16 Nov 2026" has its month in the language
  const d = key.replace(dated, (m, short: string) => months[monthNames.indexOf(short)] ?? m);
  if (d !== key && !/[A-Za-z]{3}/.test(d.replace(/\b(am|pm|AM|PM)\b/g, ''))) out = d;
 }
 // "No works yet." when the dictionary has "No works yet"
 if (out === undefined && /[^.]\.$/.test(key)) {
  const bare = lookup(key.slice(0, -1), depth);
  if (bare !== undefined) out = /[.।]$/.test(bare) ? bare : bare + stop;
 }
 // Pieces joined by " · " ("No GSTIN · registered first", "127.0.0.1 · signed in 16 Nov · last active 17 Nov") are
 // looked up one by one; it counts only when a piece with words was found.
 if (out === undefined && depth === 0 && key.includes(' · ')) {
  let found = false;
  const pieces = key.split(' · ').map((p) => { const tp = /[A-Za-z]{2}/.test(p) ? lookup(p, 1) : undefined; if (tp !== undefined) found = true; return tp ?? p; });
  if (found) out = pieces.join(' · ');
 }
 // Sentences put together in one paragraph: each is looked up, and the paragraph counts only when every one was found.
 if (out === undefined && depth === 0 && /[.!?]\s+[A-Z0-9]/.test(key)) {
  const sentences = key.split(/(?<=[.!?])\s+(?=[A-Z0-9])/);
  if (sentences.length > 1) {
   const done = sentences.map((s) => lookup(s, 1));
   if (done.every((s) => s !== undefined)) out = done.join(' ');
  }
 }
 return out;
}

/** The text in the language shown (unchanged in English or when the dictionary has no such words). */
export function t(text: string): string {
 if (!words || !text) return text;
 const key = norm(text);
 if (key.length < 2 || key.length > 800 || !/[A-Za-z]/.test(key)) return text;
 const out = lookup(key);
 if (out === undefined) return text;
 const lead = /^\s*/.exec(text)![0], trail = /\s*$/.exec(text)![0];
 return lead + out + trail;
}

// ---- the page
const attrs = ['placeholder', 'title', 'aria-label', 'alt'];
interface Done { en: string; out: string }
const doneText = new WeakMap<Text, Done>();
const doneAttr = new WeakMap<Element, Record<string, Done>>();
// Never touched at all; and text inside these (a text area's text is what was typed), though their own placeholder,
// title and aria-label are the app's words.
const keep = '[translate="no"],.notranslate,script,style,[contenteditable=""],[contenteditable="true"]';
const keepText = keep + ',textarea,code,pre,kbd,samp';
const kept = (el: Element) => el.closest(keep) !== null;

function text(node: Text) {
 const done = doneText.get(node);
 if (done && node.data === done.out) return;
 const el = node.parentElement;
 if (!el || el.closest(keepText)) return;
 const out = t(node.data);
 if (out === node.data) { if (done) doneText.delete(node); return; }
 doneText.set(node, { en: node.data, out });
 node.data = out;
}
function element(el: Element) {
 if (el.closest(keep)) return;
 let done = doneAttr.get(el);
 for (const name of attrs) {
  const v = el.getAttribute(name);
  if (!v) continue;
  const was = done?.[name];
  if (was && v === was.out) continue;
  const out = t(v);
  if (out === v) { if (was) delete done![name]; continue; }
  if (!done) doneAttr.set(el, (done = {}));
  done[name] = { en: v, out };
  el.setAttribute(name, out);
 }
}
function tree(root: Node) {
 if (root.nodeType === Node.TEXT_NODE) return text(root as Text);
 if (root.nodeType !== Node.ELEMENT_NODE && root.nodeType !== Node.DOCUMENT_NODE) return;
 if (root.nodeType === Node.ELEMENT_NODE) { if (kept(root as Element)) return; element(root as Element); }
 const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
  acceptNode: (n) => n.nodeType === Node.ELEMENT_NODE && (n as Element).matches(keep) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
 });
 for (let n = walker.nextNode(); n; n = walker.nextNode()) {
  if (n.nodeType === Node.TEXT_NODE) text(n as Text);
  else element(n as Element);
 }
}
/** Puts every text this module changed back to its English. */
function restore() {
 const walker = document.createTreeWalker(document.documentElement, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
 for (let n = walker.nextNode(); n; n = walker.nextNode()) {
  if (n.nodeType === Node.TEXT_NODE) { const d = doneText.get(n as Text); if (d && (n as Text).data === d.out) (n as Text).data = d.en; doneText.delete(n as Text); continue; }
  const el = n as Element, d = doneAttr.get(el);
  if (!d) continue;
  for (const [name, v] of Object.entries(d)) if (el.getAttribute(name) === v.out) el.setAttribute(name, v.en);
  doneAttr.delete(el);
 }
}

let observer: MutationObserver | null = null;
function watch() {
 if (observer) return;
 observer = new MutationObserver((records) => {
  for (const r of records) {
   if (r.type === 'childList') r.addedNodes.forEach(tree);
   else if (r.type === 'characterData') text(r.target as Text);
   else if (r.type === 'attributes') element(r.target as Element);
  }
  // what this module wrote itself needs no second look
  observer?.takeRecords();
 });
 observer.observe(document.documentElement, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: attrs });
}
function unwatch() { observer?.disconnect(); observer = null; }

// Browser dialogs (confirm, alert, prompt) say their words in the language too.
let patched = false;
function patchDialogs() {
 if (patched) return;
 patched = true;
 const confirm = window.confirm.bind(window), alert = window.alert.bind(window), prompt = window.prompt.bind(window);
 window.confirm = (m?: string) => confirm(t(String(m ?? '')));
 window.alert = (m?: unknown) => alert(t(String(m ?? '')));
 window.prompt = (m?: string, d?: string) => prompt(t(String(m ?? '')), d);
}

/** Shows the app in a language, and keeps it for this device. */
export async function setLang(code: Lang) {
 try { localStorage.setItem(storageKey, code); } catch { /* private mode */ }
 if (code === 'en') {
  unwatch();
  if (words) restore();
  words = null; templates = [];
  lang.code = 'en';
  document.documentElement.lang = 'en';
  return;
 }
 lang.loading = true;
 try {
  const dict = await dictionary(code);
  unwatch();
  if (words) restore();
  load(dict, code);
  lang.code = code;
  document.documentElement.lang = code;
  patchDialogs();
  tree(document.documentElement);
  watch();
 } finally {
  lang.loading = false;
 }
}

/** At start-up: the language this device chose, before the first page draws (it waits up to 3 seconds for the words). */
export async function startLang() {
 const code = savedLang();
 if (code === 'en') return;
 await Promise.race([setLang(code).catch(() => undefined), new Promise((r) => setTimeout(r, 3000))]);
}
