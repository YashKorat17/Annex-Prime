import { dieText, type Die } from './dies';
// Stickers for dies (DieLabels.svelte): each has the QR code of the die's code and, where there is room, the code in letters, the name
// and the category. They print on an A4 sheet to cut apart, or one to a page on a label roll. The code is always plain black squares
// on white, whatever look the company chose for its other codes: a die is small, and its sticker gets dirty.
// dielabelpdf.ts draws them; it loads only when some are made.

export interface DieLabelLook { size: string; sheet: boolean; copies: number; link: boolean; name: boolean; category: boolean }
export const dieLabelStart: DieLabelLook = { size: '25x15', sheet: true, copies: 1, link: false, name: true, category: false };
/** Width and height in mm. The squares have the QR code above and the die's code under it, the wide ones the words beside it. */
export const dieLabelSizes: Record<string, { w: number; h: number; label: string }> = {
 '12x14': { w: 12, h: 14, label: '12 × 14 mm · QR and code' }, '15x17': { w: 15, h: 17, label: '15 × 17 mm · QR and code' }, '25x15': { w: 25, h: 15, label: '25 × 15 mm' },
 '38x25': { w: 38, h: 25, label: '38 × 25 mm' }, '50x25': { w: 50, h: 25, label: '50 × 25 mm' }, '50x50': { w: 50, h: 54, label: '50 × 54 mm · large QR' },
};
export const dieLabelSize = (id: string) => dieLabelSizes[id] ?? dieLabelSizes['25x15'];
/** What the QR code holds: the code alone, which makes the smallest one, or a link any phone's camera opens the die with. */
export const dieLabelText = (die: Die, look: DieLabelLook) => dieText(die, look.link);
/** The lines beside the QR code, after the die's code. */
export const dieLabelLines = (die: Die, look: DieLabelLook) => [look.name ? die.name : '', look.category ? die.category : ''].filter(Boolean);
