import { api, type Reply } from './api';
import type { IndustryKey } from './industry';
// Pages that show or hide by what the business works in and by the site's switches, read wherever menus and links are drawn.
// metalStock: the metal the app is in has fine, so it has metal stock and samples given for purity (an imitation metal, such as General,
// has neither);
// plans: root shows the Plans page (root console → Plans; off until root turns it on). loaded: the
// site's switches came back, so a hidden page can be turned away rather than flash.
// industry: the company's (industry.ts), so menus fit the business: its icon on Products, Processes only where it makes or works on goods.
export const gates = $state({ metalStock: true, plans: false, loaded: false, industry: '' as IndustryKey | '' });
let asked: Promise<void> | undefined;
export function loadSiteFlags(again = false) {
 if (asked && !again) return asked;
 asked = api<Reply<{ plansPage: boolean }>>('/public/site').then(r => { gates.plans = !!r.data?.plansPage; }).catch(() => { /* the page stays hidden */ }).finally(() => { gates.loaded = true; });
 return asked;
}
// A page that one of the switches hides: off the menus, search and footers, and turned away when opened.
export const gatedOff = (href: string) => ((href === '/metal-stock' || href === '/purity') && !gates.metalStock) || (href === '/plans' && !gates.plans);
