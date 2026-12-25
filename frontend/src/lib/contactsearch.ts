// Finding people on the Contacts page from a sentence: "silver wholesalers in Rajkot who give credit", "couriers not in Surat".
//
// It asks no service: a sentence is read against the words the company's own contacts hold. A tag named in it counts as that
// tag; any other word counts when somebody's tags, name, business, city, kind or notes hold it, in another form too
// (wholesaler, wholesalers) or a letter off. Small words (who, give me) say nothing and are passed over; the others that
// nobody has are told apart, for the page to say so. Everyone who answers all that counts is found. When nobody does,
// those who answer the most of it are, the nearest first.

export interface Person { key: string; text: string; tags: string[] }
/** used and not are what the sentence was read as, unknown its words that nobody has; whole says that those found answer all of used. */
export interface Found { keys: string[]; used: string[]; not: string[]; unknown: string[]; whole: boolean }

// Words of a question that a name or a note may hold as well, where they would mean nothing. English, and Hindi and
// Gujarati as they are typed in English letters.
const small = new Set(('a an and any all am are at be by can do does find for from get give gives giving has have having he her him his i in is it list '
 + 'looking me my near need no of on or our please people person search she show some that the their them there they this to us want wants we what where '
 + 'which who whom whose will with you your contact contacts number numbers someone everyone anybody '
 + 'ka ke ki ko me mein se hai hain wala wale wali chahiye koi sab na ni nu ne ma thi che chhe vala mate joie').split(' '));
const against = new Set(['not', 'without', 'except', 'excluding', 'nahi', 'nahin', 'nathi', 'sivay', 'vagar']);

const tokens = (s: string) => s.toLowerCase().match(/[\p{L}\p{M}\p{N}]+/gu) ?? [];
// The part of an English word its forms share: wholesale, wholesaler and wholesalers are all wholesal. Three letters stay at least.
const stem = (w: string) => {
 if (!/^[a-z]{4,}$/.test(w)) return w;
 if (/[^aeiou]ies$/.test(w)) return `${w.slice(0, -3)}y`;
 for (const end of ['ings', 'ing', 'ers', 'er', 'es', 'ed', 's', 'e']) if (w.endsWith(end) && w.length - end.length >= 3 && !(end === 's' && w.endsWith('ss'))) return w.slice(0, -end.length);
 return w;
};
// Whether one letter added, dropped or changed, or two beside each other swapped, makes a into b.
const oneOff = (a: string, b: string) => {
 if (Math.abs(a.length - b.length) > 1) return false;
 let i = 0; while (i < a.length && a[i] === b[i]) i++;
 const x = a.slice(i), y = b.slice(i);
 return x.slice(1) === y.slice(1) || x.slice(1) === y || x === y.slice(1) || (x.length > 1 && x[0] === y[1] && x[1] === y[0] && x.slice(2) === y.slice(2));
};

/** contactIndex reads the people once, whenever they or the tags change; its find answers as one types. names are all the
 * company's tags: one that nobody has yet is a tag all the same, and finds nobody. */
export function contactIndex(people: Person[], names: string[]) {
 // Who holds each word, and who has each tag, by the people's places in the list.
 const holders = new Map<string, Set<number>>(), tagged = new Map<string, { name: string; words: string[]; on: Set<number> }>();
 const add = (word: string, i: number) => { const s = holders.get(word); if (s) s.add(i); else holders.set(word, new Set([i])); };
 const tagOf = (name: string) => { const words = tokens(name).map(stem), id = words.join(' '); let t = tagged.get(id); if (!t) tagged.set(id, t = { name, words, on: new Set() }); return t; };
 names.forEach(tagOf);
 people.forEach((p, i) => {
  for (const w of tokens(p.text)) add(stem(w), i);
  for (const name of p.tags) {
   const t = tagOf(name);
   for (const w of t.words) add(w, i);
   t.on.add(i);
  }
 });
 // The longest first, so "silver chain" is that tag before it is "silver".
 const tags = [...tagged.values()].sort((a, b) => b.words.length - a.words.length);
 // A word being typed finds what starts with it; one that finds nobody may be a letter off.
 const who = (word: string): Set<number> => {
  const s = stem(word), out = new Set<number>(), take = (test: (w: string) => boolean) => { for (const [w, on] of holders) if (test(w)) for (const i of on) out.add(i); };
  take(w => w === s || (word.length >= 3 && w.startsWith(word)));
  if (!out.size && s.length >= 4 && !/\d/.test(s)) take(w => w.length >= 4 && oneOff(s, w));
  return out;
 };

 return function find(sentence: string): Found {
  const words = tokens(sentence), want: { label: string; on: Set<number> }[] = [], not: { label: string; on: Set<number> }[] = [], unknown: string[] = [];
  let turned = false;
  for (let at = 0; at < words.length;) {
   const tag = tags.find(t => t.words.length && t.words.every((w, k) => at + k < words.length && stem(words[at + k]) === w));
   if (tag) {
    // Those whose own words say the same without the tag count too: silver and chain apart, or in a business's name.
    const same = tag.words.map(w => holders.get(w) ?? new Set<number>()).reduce((a, b) => new Set([...a].filter(i => b.has(i))));
    (turned ? not : want).push({ label: tag.name, on: turned ? tag.on : new Set([...tag.on, ...same]) });
    at += tag.words.length; turned = false; continue;
   }
   const word = words[at++];
   if (against.has(word)) { turned = true; continue; }
   if (small.has(word)) continue;
   const on = who(word);
   if (on.size) { (turned ? not : want).push({ label: word, on }); turned = false; }
   else unknown.push(word);
  }
  const out = new Set(not.flatMap(t => [...t.on])), hits = new Map<number, number>();
  // "Not in Surat" alone is everyone else.
  if (!want.length && not.length) people.forEach((_, i) => hits.set(i, 0));
  for (const t of want) for (const i of t.on) hits.set(i, (hits.get(i) ?? 0) + 1);
  for (const i of out) hits.delete(i);
  const best = Math.max(0, ...hits.values()), whole = best === want.length;
  // Short of all of it, half is the least that is worth showing.
  const least = whole ? best : Math.max(1, Math.ceil(want.length / 2));
  const keys = [...hits].filter(([, n]) => n >= least).sort((a, b) => b[1] - a[1] || a[0] - b[0]).map(([i]) => people[i].key);
  return { keys, used: want.map(t => t.label), not: not.map(t => t.label), unknown, whole };
 };
}
