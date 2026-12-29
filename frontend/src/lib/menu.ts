import { BookImage, Globe, BookUser, Calculator, ScrollText, Sparkles, LayoutDashboard, Building, ScanLine, Users, Gem, Warehouse, ReceiptText, FileText, Wallet, ShoppingBag, ArrowDownLeft, Coins, ShieldCheck, History, Settings, Store, Network, HardHat, Hammer, HandCoins, LifeBuoy, Bell, Building2, Printer, Tag, Cable, UserRound, MonitorSmartphone, Workflow, Flame, BellRing, Crown, CalendarRange, BadgeIndianRupee, MonitorCog, HardDrive, BadgePlus, TrendingUp, Braces, DraftingCompass, Stamp, FlaskConical } from '@lucide/svelte';
import { canLiveRate, canRead, canWrite, hasFeature, pageOpens, type User } from './types';
import { masterUrl } from './site';
import { desktop } from './desktop';
import { pageArea, pageOpensFor } from './roles';
import { gatedOff, gates } from './gates.svelte';
import { industryByKey, industryIcons } from './industry';
// The app's pages: the sidebar lists the everyday ones (menu) and More apps (/apps) the rest as buttons (apps); global search finds both
// by the same names. An app keeps its section, and about says what it is for on its button.
export type MenuItem = { href: string; label: string; icon: typeof Users; about?: string };
export type MenuSection = { title: string; items: MenuItem[] };
// Backups are the root account's alone (one per server, for good); nobody else sees them, owners included.
// The cost marginer is off the sidebar: products open it, and global search still finds it (searchPages).
// What a role does not open (staff do not see what the company spends and pays its people; a custom role only what it names:
// roles.ts) stays off the menu with its empty sections.
// A page the account's plan leaves out (root console → Plans) is off the menu too; the API refuses it anyway. So is the Purity Counter
// while the app is in a metal without a purity.
// The menus fit the industry: Processes (making steps on products) only for a business that makes or works on goods; the page itself
// stays open from products and search. A company from before industries (none yet) keeps everything.
const industryOff = (href: string) => href === '/processes' && !!gates.industry && !industryByKey(gates.industry)?.making;
const productIcon = () => gates.industry ? industryIcons[gates.industry] : Gem;
const allowed = (user: User, sections: MenuSection[]) => sections.map(s => ({ ...s, items: s.items.filter(i => pageOpensFor(user.role, i.href) && pageOpens(i.href) && !gatedOff(i.href) && !industryOff(i.href)) })).filter(s => s.items.length);
export const moreApps: MenuItem = { href: '/apps', label: 'More apps', icon: BadgePlus };
// Storage stands in More apps; a role of the company's own that opens it (a CAD designer, the Wax Department) has it in the sidebar.
const storage: MenuItem = { href: '/storage', label: 'Storage', icon: HardDrive, about: 'Files, videos and CAD designs in folders, shared with whom you choose' };
const storageFirst = (user: User) => user.role.includes('{') && canRead(user.role, 'storage');
// The CAD Designer stands in More apps as Storage does; a role of the company's own that opens the designs (a CAD designer) has it in
// the sidebar, as it works there all day. Such a role has it once it opens the designs, all files, or only what it is given by name
// (a role with nothing but downloads).
const cad: MenuItem = { href: '/cad', label: 'CAD Designer', icon: DraftingCompass, about: 'CAD designs with their diamonds, weights and categories, shared by folder, person or timed link' };
const byNameOnly = (user: User) => user.role.includes('{') && canRead(user.role, 'downloads') && !canRead(user.role, 'storage') && !canRead(user.role, 'designs');
const cadFirst = (user: User) => canRead(user.role, 'storage') || canRead(user.role, 'designs') || byNameOnly(user);
const cadInSidebar = (user: User) => user.role.includes('{') && cadFirst(user);
// The PDF Maker makes brochures of products and of CAD designs, for whoever sees either.
const pdfMaker: MenuItem = { href: '/pdf-maker', label: 'PDF Maker', icon: BookImage, about: 'Brochures of your products and CAD designs with photos, to send or print' };
// Links are pages of the products for customers, with banners, categories and a search; a brochure of the PDF Maker can be one too.
const links: MenuItem = { href: '/links', label: 'Links', icon: Globe, about: 'Web pages of your products to send to customers, with banners and a search' };
export const menu = (user: User): MenuSection[] => allowed(user, [
 { title: '', items: [{ href: '/', label: 'Overview', icon: LayoutDashboard }, moreApps] },
 { title: 'Sales', items: [{ href: '/customers', label: 'Customers', icon: Users }, { href: '/invoices', label: 'Invoices', icon: ReceiptText }, { href: '/purity', label: 'Purity Counter', icon: FlaskConical }, { href: '/retail', label: 'Retail invoices', icon: Store }, { href: '/estimates', label: 'Estimates', icon: FileText }, { href: '/payments', label: 'Payments', icon: Wallet }] },
 { title: 'Inventory', items: [{ href: '/products', label: 'Products', icon: productIcon() }, { href: '/metal-stock', label: 'Metal stock', icon: Coins }, ...(cadInSidebar(user) ? [cad] : [])] },
 ...(storageFirst(user) ? [{ title: 'Files', items: [storage] }] : []),
 { title: 'Finance', items: [{ href: '/expenses', label: 'Expenses & Incomes', icon: ArrowDownLeft }] },
 { title: 'Annex Ecosystem', items: [{ href: '/aes', label: 'AES invoices', icon: Network }] },
 { title: 'Workspace', items: [{ href: '/settings', label: 'Settings', icon: Settings }] },
]);
// The dies stand beside the CAD Designer their designs come from.
const dies: MenuItem = { href: '/dies', label: 'Dies', icon: Stamp, about: 'Every die by its code, with its photos, CAD files and products' };
// More apps, by what the work is: selling, the stock, designing and making, the workers, planning, insights, files and printing, and the
// business itself. The page (AppsPage.svelte) shows each as a small button; about is what it says when pointed at.
export const apps = (user: User): MenuSection[] => {
 const admin = ['owner', 'admin'].includes(user.role);
 return allowed(user, [
  { title: 'Sales', items: [{ href: '/orders', label: 'Orders', icon: ShoppingBag, about: 'Customer orders to make or deliver' }, { href: '/contacts', label: 'Contacts', icon: BookUser, about: 'Phone numbers and addresses of everybody you deal with' }, links, { href: '/care', label: 'Customer care', icon: LifeBuoy, about: canWrite(user.role, 'customers') && hasFeature('care') ? 'Reports from your customers, and problems to AnnexOne' : 'Report a problem to AnnexOne' }] },
  { title: 'Stock', items: [{ href: '/racks', label: 'Racks', icon: Warehouse, about: 'What sits on each rack' }, { href: '/scanner', label: 'Scanner', icon: ScanLine, about: 'Scan products and dies with this phone' }, { href: '/melting', label: 'Melting Process', icon: Flame, about: 'Metal melted together, its purity and its loss' }] },
  { title: 'Design and making', items: [...(cadFirst(user) && !cadInSidebar(user) ? [cad] : []), dies, { href: '/processes', label: 'Processes', icon: Workflow, about: 'The making steps of your products, who does them and what they cost' }] },
  { title: 'Work', items: [{ href: '/employees', label: 'Employees', icon: HardHat, about: 'Workers, affiliate partners and their balances' }, { href: '/works', label: 'Works', icon: Hammer, about: 'Work given out and its templates' }, { href: '/wages', label: 'Work payments', icon: HandCoins, about: 'Money paid to workers' }] },
  { title: 'Planning', items: [{ href: '/reminders', label: 'Annex Reminder', icon: BellRing, about: 'Tasks, calls, meetings, salaries, bills and orders due' }, { href: '/planner', label: 'Planner', icon: CalendarRange, about: 'Plans with milestones and due dates, reminded in Annex Reminder' }] },
  { title: 'Insights', items: [{ href: '/ai', label: 'Statistics', icon: Sparkles, about: 'Profit, what to expect, what sells, top customers and what to refill' }, ...(canLiveRate(user) ? [{ href: '/liverates', label: 'Live rates', icon: TrendingUp, about: 'Live bullion and MCX rates' }] : [])] },
  // AnnexOne Desktop: in the app its own Settings window (desktop.ts), in a browser its download page.
  { title: 'Files and printing', items: [...(storageFirst(user) ? [] : [storage]), ...(canRead(user.role, 'products') || cadFirst(user) ? [pdfMaker] : []), desktop ? { href: '/desktop', label: 'Desktop settings', icon: MonitorCog, about: 'This computer: print queue, layouts, printers, scale and updates' } : { href: '/downloads', label: 'AnnexOne Desktop', icon: Printer, about: 'AnnexOne as a Windows app, with instant printing and scales: download and set up' }, ...(canWrite(user.role, 'printing') ? [{ href: '/apis', label: 'Label APIs', icon: Braces, about: 'Your own data for the labels and layouts AnnexOne Desktop prints' }] : [])] },
  { title: 'Business', items: [...(admin ? [{ href: '/team', label: 'Team', icon: ShieldCheck, about: 'Who can sign in and what they do' }, { href: '/activity', label: 'Activity log', icon: History, about: 'Every change, by whom and when' }] : []), { href: '/plans', label: 'Plans', icon: BadgeIndianRupee, about: 'What each plan opens, and your own' }, { href: '/changelog', label: 'Changelog', icon: ScrollText, about: 'Every version and what it changed' }] },
  // The root account alone: every user, plans and subscriptions, problem reports and blocked devices. The API checks it again.
  // The root console and backups are the master console's own address (master.<DOMAIN>), with its own sign-in.
  ...(user.root ? [{ title: 'AnnexOne', items: [{ href: masterUrl, label: 'Master console', icon: Crown, about: 'Root console and backups, on their own address' }] }] : []),
 ]);
};
// Phones and tablets: the tab bar at the bottom holds the everyday pages; its Menu button opens the sidebar with the rest.
export const tabBar = (user: User): MenuItem[] => [
 { href: '/', label: 'Home', icon: LayoutDashboard },
 { href: '/invoices', label: 'Invoices', icon: ReceiptText },
 { href: '/customers', label: 'Customers', icon: Users },
 { href: '/products', label: 'Products', icon: productIcon() },
 { href: '/payments', label: 'Payments', icon: Wallet },
].filter(i => pageOpensFor(user.role, i.href) && pageOpens(i.href));
// Where signing in lands when the role does not open the overview: the first page it was given and may change, else the first it was
// given to look at, else its account. Everybody's pages do not count, Storage and the CAD Designer only when the role opens them; who
// is only given files by name lands on the CAD Designer.
export const firstPage = (user: User) => {
 const area = (href: string) => href === '/storage' && canRead(user.role, 'storage') ? 'storage' : href === '/cad' && canRead(user.role, 'designs') ? 'designs' : pageArea(href);
 const given = [...menu(user), ...apps(user)].flatMap(s => s.items).filter(i => area(i.href));
 return (given.find(i => canWrite(user.role, area(i.href))) ?? given[0])?.href ?? (byNameOnly(user) ? '/cad' : '/settings?tab=account');
};
// Pages global search finds that neither the sidebar nor More apps lists.
export const searchPages: (MenuItem & { section: string })[] = [{ href: '/marginer', label: 'Cost marginer', icon: Calculator, section: 'Inventory' }];
// Settings tabs: /settings?tab=<value>. Companies (register another, switch) is the owner's alone; settingsTabsFor leaves it out for the rest.
export const settingsTabs = [['business', 'Business', Building2], ['companies', 'Companies', Building], ['working', 'Metal and weights', Gem], ['notifications', 'Notifications', Bell], ['aes', 'Annex Ecosystem', Network], ['racks', 'Racks', Warehouse], ['printing', 'Printing', Printer], ['io', 'Printing & I/O Devices', Cable], ['labels', 'Labels', Tag], ['account', 'Your account', UserRound], ['devices', 'Devices and safety', MonitorSmartphone]] as const;
// Printing & I/O Devices is AnnexOne Desktop's, which the account's plan may leave out.
// Metal and weights is Goods and units for a business with no gold or silver.
const tabNamed = (t: (typeof settingsTabs)[number]) => t[0] === 'working' && gates.industry && gates.industry !== 'jewellery' ? [t[0], 'Goods and units', t[2]] as unknown as typeof t : t;
// A custom role has its own account and devices, and the printing pages when it opens Printing.
const ownTabs = ['account', 'devices'], printTabs = ['printing', 'io', 'labels'];
export const settingsTabsFor = (user: User | null) => settingsTabs.map(tabNamed).filter(([v]) => (!user?.role.includes('{') || ownTabs.includes(v) || (printTabs.includes(v) && canWrite(user.role, 'printing'))) && (v !== 'companies' || user?.role === 'owner') && (v !== 'io' || hasFeature('printing')));
