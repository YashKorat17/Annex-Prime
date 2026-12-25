import { designCode, type StorageItem } from './storage';
import { grams } from './types';
// Stickers for the dies of CAD designs (CadLabels.svelte): each has the QR code of the design's ID and, where there is room, the ID in
// letters, the name, the weight and the category. They print on an A4 sheet to cut apart, or one to a page on a label roll. The code is
// always plain black squares on white, whatever look the company chose for its other codes: a die is small, and its sticker gets dirty.
// cadlabelpdf.ts draws them; it loads only when some are made.

export interface CadLabelLook { size: string; sheet: boolean; copies: number; link: boolean; name: boolean; weight: boolean; category: boolean }
export const cadLabelStart: CadLabelLook = { size: '25x15', sheet: true, copies: 1, link: false, name: true, weight: true, category: false };
/** Width and height in mm. The squares have the code above and the ID under it, the wide ones the words beside the code. */
export const cadLabelSizes: Record<string, { w: number; h: number; label: string }> = {
 '12x14': { w: 12, h: 14, label: '12 × 14 mm · code and ID' }, '15x17': { w: 15, h: 17, label: '15 × 17 mm · code and ID' }, '25x15': { w: 25, h: 15, label: '25 × 15 mm' },
 '38x25': { w: 38, h: 25, label: '38 × 25 mm' }, '50x25': { w: 50, h: 25, label: '50 × 25 mm' }, '50x50': { w: 50, h: 54, label: '50 × 54 mm · large code' },
};
export const cadLabelSize = (id: string) => cadLabelSizes[id] ?? cadLabelSizes['25x15'];
/** What the QR code holds: the ID alone, which makes the smallest code, or a link any phone's camera opens the design with. */
export const cadLabelText = (item: StorageItem, link: boolean) => link ? `${location.origin}/cad?design=${designCode(item)}` : designCode(item);
/** The lines beside the code, after the ID. */
export const cadLabelLines = (item: StorageItem, look: CadLabelLook) => [look.name ? item.name.replace(/\.[a-z0-9]{2,5}$/i, '') : '', [look.weight && item.specs?.weightMg ? grams(item.specs.weightMg) : '', look.category ? item.specs?.category ?? '' : ''].filter(Boolean).join(' · ')].filter(Boolean);
