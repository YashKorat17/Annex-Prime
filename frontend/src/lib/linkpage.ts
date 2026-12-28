import type { BrochureStyle } from './brochure';
import type { PrintAccent } from './accents';
// A link's page as its visitors get it (/catalog/<token>, brochures.rs open_brochure), and the small things its parts share.
// Nothing here pulls in the app's own code: the page opens on a stranger's phone, often on a slow line.

/** One product or design. photos are image IDs, the main one first; section is the heading it stands under. */
export interface LinkItem { id: string; title: string; section: string; notes: string; photos: string[]; facts: [string, string][] }
/** A wide picture at the top. to: where its button leads: products, page:<id> of a page of the link, or in:<heading>. */
export interface LinkBanner { image: string; title: string; text: string; button: string; to: string }
export interface LinkPage { id: string; title: string; text: string; image: string }
export interface LinkContact { phone: string; whatsapp: string; email: string; address: string; hours: string; instagram: string; facebook: string; youtube: string; map: string }
export interface LinkSite { notice: string; banners: LinkBanner[]; pages: LinkPage[]; contact: LinkContact }
export interface LinkShown extends Partial<LinkSite> {
 title: string; subtitle: string; style: BrochureStyle; accent: PrintAccent; cover: boolean; fill: boolean; by: string;
 business: { name: string; logo: string; phone?: string; email?: string; place?: string }; items: LinkItem[];
}
export const noContact = (): LinkContact => ({ phone: '', whatsapp: '', email: '', address: '', hours: '', instagram: '', facebook: '', youtube: '', map: '' });

/** Where a visitor is on the page, from the part of the address after #: a heading, a page of words, contact, one item. */
export interface LinkPlace { view: 'products' | 'page' | 'contact'; page: string; head: string | null; see: string }
export function placeOf(hash: string): LinkPlace {
 const at = hash.replace(/^#/, ''), cut = at.indexOf('='), key = cut < 0 ? at : at.slice(0, cut);
 let value = '';
 try { value = cut < 0 ? '' : decodeURIComponent(at.slice(cut + 1)); } catch { /* a broken address is the front page */ }
 return { view: key === 'page' ? 'page' : key === 'contact' ? 'contact' : 'products', page: key === 'page' ? value : '', head: key === 'in' ? value : null, see: key === 'see' ? value : '' };
}
export const toItem = (id: string) => `#see=${encodeURIComponent(id)}`;
export const toHead = (head: string | null) => head === null ? '#products' : `#in=${encodeURIComponent(head)}`;
export const toPage = (id: string) => `#page=${encodeURIComponent(id)}`;

/** The heading an item is found under in the list of categories: its own, or its category when that shows. */
export const headOf = (x: LinkItem) => x.section || x.facts.find(f => f[0] === 'Category')?.[1] || '';
export const codeOf = (x: LinkItem) => x.facts.find(f => f[0] === 'Code')?.[1] ?? '';
/** What an item says under each label. Lines with the same label, as those a business writes itself may have, stand below each other. */
export function said(x: LinkItem) { const all = new Map<string, string>(); for (const [label, value] of x.facts) all.set(label, all.has(label) ? `${all.get(label)}\n${value}` : value); return all; }
/** What a search looks in, without marks over the letters, so "kada" finds "Kadā". */
export const plain = (s: string) => s.toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f]/g, '');
export const initials = (name: string) => name.split(/\s+/).map(v => v[0] ?? '').join('').slice(0, 2).toUpperCase();
export const still = () => typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;
