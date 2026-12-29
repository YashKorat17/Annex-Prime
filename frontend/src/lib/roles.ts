import { canRead } from './types';
// Custom roles (Team → Roles): what each can open, area by area. The same areas as the API's (backend general/roles.rs), which
// checks every request; here they decide what the app shows.
export type RoleLevel = '' | 'r' | 'w';
export interface Role { id: string; name: string; about?: string; perms: string[] }
export interface Area { key: string; label: string; about: string; group: string; readOnly?: boolean }
// A role opens no file by itself: the owner names people on files and folders (StorageAccess.svelte), and says there whether they download
// or change them. Roles saved before v2.02 may also hold downloads, which asks for nothing any more.
export const areas: Area[] = [
 { key: 'customers', label: 'Customers', about: 'Customers, suppliers, balances, contacts and customer care', group: 'Sales' },
 { key: 'invoices', label: 'Invoices', about: 'Sales, purchases, returns and Annex Ecosystem', group: 'Sales' },
 { key: 'retail', label: 'Retail invoices', about: 'Counter bills and their payments', group: 'Sales' },
 { key: 'estimates', label: 'Estimates', about: 'Estimates', group: 'Sales' },
 { key: 'orders', label: 'Orders', about: 'Customer orders and purchase orders', group: 'Sales' },
 { key: 'payments', label: 'Payments', about: 'Money and fine received and paid', group: 'Sales' },
 { key: 'products', label: 'Products', about: 'Products, stock, processes, labels and scanner', group: 'Inventory' },
 { key: 'racks', label: 'Racks', about: 'What sits on each rack', group: 'Inventory' },
 { key: 'dies', label: 'Dies', about: 'Dies with their photos, codes, CAD files and products', group: 'Inventory' },
 { key: 'commodities', label: 'Metal stock', about: 'Fine metal in and out, melting', group: 'Inventory' },
 { key: 'expenses', label: 'Expenses', about: 'Expenses, incomes and Annex Reminder', group: 'Finance' },
 { key: 'employees', label: 'Employees', about: 'Workers and their balances', group: 'Work' },
 { key: 'works', label: 'Works', about: 'Work given out and taken back', group: 'Work' },
 { key: 'wages', label: 'Work payments', about: 'Money and weight paid to workers', group: 'Work' },
 { key: 'overview', label: 'Overview', about: 'The home page: the business’s totals', group: 'Business', readOnly: true },
 { key: 'statistics', label: 'Statistics', about: 'Sales, profit, demand and customers', group: 'Business', readOnly: true },
 { key: 'planner', label: 'Planner', about: 'Plans with milestones', group: 'Business' },
 { key: 'storage', label: 'Storage', about: 'The Storage page, with the files and folders you give them there; change also adds their own at Home', group: 'Business' },
 { key: 'designs', label: 'CAD designs', about: 'The CAD Designer in their menu, with the designs and folders you give them there', group: 'Business', readOnly: true },
 { key: 'printing', label: 'Printing', about: 'AnnexOne Desktop, its printers and label APIs', group: 'Business' },
];
// What a form cannot do without: ticking one opens these to look at (they can be closed again).
export const areaNeeds: Record<string, string[]> = { invoices: ['customers', 'products'], retail: ['customers', 'products'], estimates: ['customers', 'products'], orders: ['customers', 'products'], payments: ['customers', 'invoices'], racks: ['products'], works: ['employees', 'products'], wages: ['employees'] };
// The area of each page that is not a module's records; a page named in neither (settings, downloads, plans…) is everybody's.
// So are Storage and the CAD Designer: a person without its right still has the files given to them by name there. The PDF Maker
// shows a role the products, the designs or both, whichever it may see.
const pageAreas: Record<string, string> = { '/': 'overview', '/metal-stock': 'commodities', '/melting': 'commodities', '/processes': 'products', '/marginer': 'products', '/links': 'products', '/scanner': 'products', '/aes': 'invoices', '/purity': 'invoices', '/contacts': 'customers', '/reminders': 'expenses', '/ai': 'statistics', '/predictions': 'statistics', '/apis': 'printing', '/storage': '', '/cad': '', '/pdf-maker': '', '/downloads': '' };
/** The area a page belongs to, by its address ("/customers", "/aes"); '' is everybody's. */
export const pageArea = (href: string) => pageAreas[href] ?? (areas.some(a => '/' + a.key === href) ? href.slice(1) : '');
/** Whether a role opens a page. */
export const pageOpensFor = (role: string, href: string) => { const area = pageArea(href); return !area || canRead(role, area); };
export const levelOf = (perms: string[], key: string) => (perms.find(p => p.startsWith(key + ':'))?.slice(key.length + 1) ?? '') as RoleLevel;
/** "Storage, Products (look)": what a role opens, in words. One that opens no page has only the files given to it by name. */
export const permsText = (perms: string[]) => areas.map(a => ({ a, v: levelOf(perms, a.key) })).filter(x => x.v).map(({ a, v }) => a.label + (v === 'r' && !a.readOnly ? ' (look)' : '')).join(', ') || 'Only what is given by name';
