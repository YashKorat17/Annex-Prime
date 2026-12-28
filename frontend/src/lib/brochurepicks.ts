import type { BrochureLook } from './brochure';
import type { LinkSite } from './linkpage';
// The products ticked on the Products page, or the designs ticked in the CAD Designer, for a brochure: the PDF Maker takes them when it
// opens and empties this again. Kept in the page's memory, since a few hundred of them do not fit in an address.
export const brochurePicks: { ids: string[]; designs: string[] } = { ids: [], designs: [] };
/** What the brochure says of one item in place of its own record's words; the record itself never changes. facts goes by a detail's
 * label (blank hides it), more adds lines of the brochure's own, photos are the image IDs that show, the main one first. */
export interface BrochureEdit { title?: string; notes?: string; facts?: Record<string, string>; more?: [string, string][]; photos?: string[] }
/** One product or design of a brochure. A product keeps the range groups it came from: then only its touches in those ranges show.
 * '' came by category or one by one: every touch. */
export interface BrochurePick { kind: 'product' | 'design'; id: string; groups: string[]; edit?: BrochureEdit }
/** What a brochure is made of: its items, its look, the details that show and what they stand under. A dynamic link keeps this
 * (brochures.rs) and works the rest out from the records whenever its page is opened. */
export interface BrochureBody { picks: BrochurePick[]; look: BrochureLook; show: string[]; by: string }
/** The products that come onto a link by themselves, those added later too (brochures.rs LinkAuto): all of these metals and
 * categories, none named being every one, '' being the products without a category; with a photo or in stock alone when asked. */
export interface LinkAuto { on: boolean; metals: string[]; categories: string[]; photo: boolean; stock: boolean }
/** A link as it is kept. name is what the business calls it in its own list; off: its page is closed until it is opened again. */
export interface BrochureLink extends BrochureBody { id: string; token: string; name?: string; auto?: LinkAuto; site?: LinkSite; off: boolean; madeBy: string; createdAt: string; updatedAt: string }
/** A link as the list has it, without what it is made of: GET /brochures/<id> brings that. */
export interface LinkRow { id: string; token: string; name: string; title: string; items: number; auto: boolean; off: boolean; madeBy: string; createdAt: string; updatedAt: string }
export const linkName = (l: { name?: string; title?: string }) => l.name || l.title || 'Product brochure';
export const brochureUrl = (token: string) => `${location.origin}/catalog/${token}`;
