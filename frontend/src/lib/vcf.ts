import { bareNumber, validEmail, validPhone } from './validate';
import type { ContactInput } from './types';
// The people in a .vcf file (vCard 2.1, 3.0 and 4.0), as phones, Google, Outlook and WhatsApp write them, and a file of the company's
// contacts for a phone to take in (writeVcf). The file is read in the browser, so its photos and birthdays never leave the phone; the
// server (contacts.rs) merges what this returns.

// A long line goes on in the next one, which then begins with a space; in a quoted-printable value (2.1) the line ends in "=".
function lines(text: string) {
 const out: string[] = []; let soft = false;
 for (const line of text.split(/\r\n|\r|\n/)) {
  const last = out.length - 1;
  if (soft) out[last] = out[last].slice(0, -1) + line;
  else if (/^[ \t]/.test(line) && last >= 0) out[last] += line.slice(1);
  else out.push(line);
  soft = /^[^:]*QUOTED-PRINTABLE[^:]*:/i.test(out[out.length - 1]) && line.endsWith('=');
 }
 return out;
}
// The letters behind =E0=A4=B0, in the alphabet the line names; one the browser does not know is read as UTF-8.
function unquote(value: string, charset: string) {
 const bytes: number[] = [];
 for (let i = 0; i < value.length; i++) {
  const hex = value[i] === '=' ? value.slice(i + 1, i + 3) : '';
  if (/^[0-9a-f]{2}$/i.test(hex)) { bytes.push(parseInt(hex, 16)); i += 2; } else bytes.push(...new TextEncoder().encode(value[i]));
 }
 let decoder: TextDecoder;
 try { decoder = new TextDecoder(charset || 'utf-8'); } catch { decoder = new TextDecoder(); }
 return decoder.decode(new Uint8Array(bytes));
}
const plain = (s: string) => s.replace(/\\n/gi, '\n').replace(/\\([\\,;:])/g, '$1').trim();
// A value of several parts (a name, an address): split at each ";" that is not written "\;".
const parts = (s: string) => (s.match(/(?:\\.|[^;\\])*(?:;|$)/g) ?? []).map(p => plain(p.replace(/;$/, '')));
const oneLine = (s: string) => s.replace(/\s+/g, ' ').trim();
// A number as the app writes them: no tel: before it, no extension or pause after it, no dots or slashes inside.
const number = (s: string) => oneLine(s.replace(/^tel:/i, '').replace(/[;,pwx].*$/i, '').replace(/[./]/g, ' ').replace(/[^\d+() -]/g, ''));

export type VcfFile = { contacts: ContactInput[]; unusable: number };
/** readVcf is the people of a .vcf file who have a phone number or an email, and how many had neither. */
export function readVcf(text: string): VcfFile {
 const contacts: ContactInput[] = []; let unusable = 0, card: Map<string, string[]> | null = null;
 for (const line of lines(text.replace(/^\uFEFF/, ''))) {
  if (/^\s*BEGIN:VCARD\s*$/i.test(line)) { card = new Map(); continue; }
  if (!card) continue;
  if (/^\s*END:VCARD\s*$/i.test(line)) { const one = person(card); if (one) contacts.push(one); else unusable++; card = null; continue; }
  // item1.TEL;TYPE=CELL;WAID=…:+91 …: a group, the property, what is said about it, and the value after the first ":" outside quotes.
  const m = /^(?:[\w-]+\.)?([\w-]+)((?:;(?:"[^"]*"|[^":])*)?):(.*)$/s.exec(line);
  if (!m) continue;
  const key = m[1].toUpperCase();
  if (!['FN', 'N', 'ORG', 'TITLE', 'TEL', 'EMAIL', 'ADR', 'NOTE'].includes(key)) continue;
  const value = /QUOTED-PRINTABLE/i.test(m[2]) ? unquote(m[3], /CHARSET=([\w-]+)/i.exec(m[2])?.[1] ?? '') : m[3];
  // The number marked as the main one comes first, as the app calls and messages the first.
  const list = card.get(key) ?? []; if (/\bPREF\b/i.test(m[2])) list.unshift(value); else list.push(value); card.set(key, list);
 }
 return { contacts, unusable };
}
function person(card: Map<string, string[]>): ContactInput | null {
 const first = (key: string) => card.get(key)?.find(v => v.trim()) ?? '';
 const seen = new Set<string>(), phones: string[] = [];
 for (const p of (card.get('TEL') ?? []).map(number)) { const last = p.replace(/\D/g, '').slice(-10); if (validPhone(p) && !seen.has(last)) { seen.add(last); phones.push(bareNumber(p)); } }
 // A contact has one email, of a provider AnnexOne takes; the others are kept in its notes.
 const emails = [...new Set((card.get('EMAIL') ?? []).map(e => plain(e).replace(/^mailto:/i, '').toLowerCase()).filter(Boolean))], email = emails.find(validEmail) ?? '';
 if (!phones.length && !email) return null;
 // N is surname; given name; middle names; title; suffix. The name as shown (FN) is used when there is one.
 const [last = '', given = '', middle = '', before = '', after = ''] = parts(first('N'));
 const org = parts(first('ORG')).filter(Boolean).join(', ');
 // An address is box; extra; street; city; state; PIN; country.
 const [box = '', extra = '', street = '', city = '', state = '', pin = '', country = ''] = parts(first('ADR')).map(oneLine);
 const cut = (s: string, n: number) => oneLine(s).slice(0, n);
 return {
  name: cut(plain(first('FN')) || [before, given, middle, last, after].filter(Boolean).join(' ') || org, 120), businessName: cut(org, 160), about: cut(plain(first('TITLE')), 60), phones: phones.slice(0, 10), email,
  address: cut([box, extra, street, pin, country && !/^india$/i.test(country) ? country : ''].filter(Boolean).join(', '), 300), city: cut(city, 80), state: cut(state, 80), notes: [plain(first('NOTE')), ...emails.filter(e => e !== email)].filter(Boolean).join('\n').slice(0, 1000),
 };
}

/** The people going out: what a phone's address book keeps of one. */
export interface VcfPerson { name: string; business?: string; about?: string; phones: string[]; email?: string; address?: string; city?: string; state?: string; notes?: string; tags?: string[] }
const safe = (s = '') => s.trim().replace(/\\/g, '\\\\').replace(/\r\n|\r|\n/g, '\\n').replace(/([,;])/g, '\\$1');
/** writeVcf is a .vcf file of the people (vCard 3.0, which Android, iPhone, Google and Outlook all take in). */
export function writeVcf(people: VcfPerson[]): string {
 return people.map(p => {
  // Phones sort by N, whose first part is the surname: the name's last word, as readVcf puts it together again.
  const words = p.name.trim().split(/\s+/), last = words.length > 1 ? words.pop()! : '';
  const out = ['BEGIN:VCARD', 'VERSION:3.0', `N:${safe(last)};${safe(words.join(' '))};;;`, `FN:${safe(p.name)}`];
  if (p.business?.trim()) out.push(`ORG:${safe(p.business)}`);
  if (p.about?.trim()) out.push(`TITLE:${safe(p.about)}`);
  // A number kept without its country is an Indian one, and a phone abroad or WhatsApp needs the +91 to reach it.
  p.phones.forEach((n, i) => { const d = n.replace(/\D/g, ''); out.push(`TEL;TYPE=CELL${i ? '' : ',PREF'}:${n.trim().startsWith('+') || d.length !== 10 ? n.replace(/[^\d+]/g, '') : `+91${d}`}`); });
  if (p.email?.trim()) out.push(`EMAIL;TYPE=INTERNET:${safe(p.email)}`);
  if (p.address?.trim() || p.city?.trim() || p.state?.trim()) out.push(`ADR;TYPE=WORK:;;${safe(p.address)};${safe(p.city)};${safe(p.state)};;`);
  if (p.notes?.trim()) out.push(`NOTE:${safe(p.notes)}`);
  if (p.tags?.length) out.push(`CATEGORIES:${p.tags.map(safe).join(',')}`);
  return [...out, 'END:VCARD', ''].join('\r\n');
 }).join('');
}
