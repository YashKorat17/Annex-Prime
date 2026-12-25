import type { StorageItem } from './storage';
// Dies (backend general/dies.rs): each has a code of its own, printed on its sticker as a QR code, its photos, a category of the CAD
// Designer's, the CAD designs it was made from and the products it makes. A photo is an image's ID, or file- and a design's ID when
// the design's own file is the picture: imageSrc shows both, and a photo taken from a design is that design's own, kept once.
export interface Die { id: string; code: string; name: string; category: string; images: string[] | null; designIds: string[] | null; productIds: string[] | null; createdAt?: string; updatedAt?: string }
export interface DieInput { code: string; name: string; category: string; images: string[]; designIds: string[]; productIds: string[] }
/** A die opened by its code (GET /dies/:code), with the designs the person may see. */
export interface OpenDie { die: Die; designs: StorageItem[] }
/** What a die's QR code holds: its code, marked as a die's so the Scanner page tells it from a product's, or a link any phone opens. */
export const dieText = (die: Die, link: boolean) => link ? `${location.origin}/dies?die=${encodeURIComponent(die.code)}` : `DIE:${die.code}`;
/** The die's code in what a scanner read: a sticker's text, its link, or a code given by AnnexOne typed by itself. '' when there is none. */
export const readDieCode = (text: string) => {
 const t = text.trim();
 return (/^DIE:([A-Z0-9._-]{1,30})$/i.exec(t) ?? /\/dies\?die=([A-Z0-9._-]{1,30})(?:$|[&#])/i.exec(t) ?? /^(DIE-\d{4,9})$/i.exec(t))?.[1].toUpperCase() ?? '';
};
/** A design's file name without its ending, as a die or its photo is named after it. */
export const designName = (d: StorageItem) => d.name.replace(/\.[a-z0-9]{2,5}$/i, '');
/** The pictures a die can take from a design: those on its details, else its own file when that is one the person may open. */
export const designPictures = (d: StorageItem) => d.specs?.images?.length ? d.specs.images
 : /^image\/(?!.*(svg|xml))/i.test(d.mime ?? '') && d.canDownload && !d.oneTime ? [`file-${d.id}`] : [];
