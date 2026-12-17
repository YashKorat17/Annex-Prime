import { ChartSpline, Calculator, ScrollText, Sparkles, LayoutDashboard, Building, ScanLine, Users, Gem, Warehouse, ReceiptText, FileText, Wallet, ShoppingBag, ArrowDownLeft, Coins, ShieldCheck, History, Settings, Store, Network, HardHat, Hammer, HandCoins, LifeBuoy, Bell, Building2, Printer, Tag, Cable, UserRound, MonitorSmartphone, Workflow, Flame, BellRing, Crown, CalendarRange, BadgeIndianRupee, MonitorCog, HardDrive, BadgePlus, TrendingUp, PencilRuler, Layers, Braces } from '@lucide/svelte';
import { canLiveRate, canWrite, fullAi, hasFeature, pageOpens, type User } from './types';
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
// A page the account's plan leaves out (root console → Plans) is off the menu too; the API refuses it anyway.
// The sidebar fits the industry: Processes (making steps on products) only for a business that makes or works on goods; the page itself
// stays open from products and search. A company from before industries (none yet) keeps everything.
const industryOff = (href: string) => href === '/processes' && !!gates.industry && !industryByKey(gates.industry)?.making;
const productIcon = () => gates.industry ? industryIcons[gates.industry] : Gem;
const allowed = (user: User, sections: MenuSection[]) => sections.map(s => ({ ...s, items: s.items.filter(i => pageOpensFor(user.role, i.href) && pageOpens(i.href) && !gatedOff(i.href) && !industryOff(i.href)) })).filter(s => s.items.length);
export const moreApps: MenuItem = { href: '/apps', label: 'More apps', icon: BadgePlus };
// The Design pages stand in More apps for the owner and admins; a designer or the Wax Department, who work there, has them in the sidebar.
const design: MenuSection = { title: 'Design', items: [{ href: '/cad', label: 'CAD designs', icon: PencilRuler, about: 'Designs with their CAD files, pictures and diamonds' }, { href: '/wax', label: 'Wax Department', icon: Layers, about: 'New designs to print in wax, until their file is downloaded' }] };
const designFirst = (user: User) => !['owner', 'admin'].includes(user.role);
export const menu = (user: User): MenuSection[] => allowed(user, [
 { title: '', items: [{ href: '/', label: 'Overview', icon: LayoutDashboard }, moreApps] },
 { title: 'Sales', items: [{ href: '/customers', label: 'Customers', icon: Users },{ href: '/invoices', label: 'Invoices', icon: ReceiptText }, { href: '/retail', label: 'Retail invoices', icon: Store }, { href: '/estimates', label: 'Estimates', icon: FileText }, { href: '/payments', label: 'Payments', icon: Wallet }] },
 { title: 'Inventory', items: [{ href: '/products', label: 'Products', icon: productIcon() }, { href: '/processes', label: 'Processes', icon: Workflow }, { href: '/melting', label: 'Melting Process', icon: Flame }, { href: '/metal-stock', label: 'Metal stock', icon: Coins }] },
 ...(designFirst(user) ? [design] : []),
 { title: 'Finance', items: [{ href: '/expenses', label: 'Expenses & Incomes', icon: ArrowDownLeft }] },
 { title: 'Annex Ecosystem', items: [{ href: '/aes', label: 'AES invoices', icon: Network }] },
 { title: 'Workspace', items: [{ href: '/settings', label: 'Settings', icon: Settings }] },
]);
// More apps: AI insights, Scanner, Orders, Racks, Annex Reminder, Planner, all of Work, Online, Team, Backups and the Activity log.
export const apps = (user: User): MenuSection[] => {
 const admin = ['owner', 'admin'].includes(user.role);
 return allowed(user, [
  { title: 'Insights', items: [fullAi(user) ? { href: '/ai', label: 'AI insights', icon: Sparkles, about: 'Statistics, profit, forecasts, patterns and what to buy' } : { href: '/ai', label: 'Statistics', icon: Sparkles, about: 'Sales, profit, demand and customers' }, ...(fullAi(user) ? [{ href: '/predictions', label: 'Predictions', icon: ChartSpline, about: 'Sales and MCX price ahead, and what the price does to your sales' }] : []), ...(canLiveRate(user) ? [{ href: '/liverates', label: 'Live rates', icon: TrendingUp, about: 'Live bullion and MCX rates' }] : []), { href: '/scanner', label: 'Scanner', icon: ScanLine, about: 'Scan products with this phone' }] },
  { title: 'Sales', items: [{ href: '/orders', label: 'Orders', icon: ShoppingBag, about: 'Customer orders to make or deliver' }] },
  { title: 'Inventory', items: [{ href: '/racks', label: 'Racks', icon: Warehouse, about: 'What sits on each rack' }] },
  ...(designFirst(user) ? [] : [design]),
  { title: 'Finance', items: [{ href: '/reminders', label: 'Annex Reminder', icon: BellRing, about: 'Salaries, vendor bills, orders and milestones due' }] },
  { title: 'Planning', items: [{ href: '/planner', label: 'Planner', icon: CalendarRange, about: 'Plans with milestones and due dates, reminded in Annex Reminder' }] },
  { title: 'Work', items: [{ href: '/employees', label: 'Employees', icon: HardHat, about: 'Workers, affiliate partners and their balances' }, { href: '/works', label: 'Works', icon: Hammer, about: 'Work given out and its templates' }, { href: '/wages', label: 'Work payments', icon: HandCoins, about: 'Money paid to workers' }] },
  { title: 'Online', items: [{ href: '/care', label: 'Customer care', icon: LifeBuoy, about: canWrite(user.role, 'customers') && hasFeature('care') ? 'Reports from your customers, and problems to AnnexOne' : 'Report a problem to AnnexOne' }] },
  { title: 'Files', items: [{ href: '/storage', label: 'Storage', icon: HardDrive, about: 'Store files, videos and folders, and share them with others' }] },
  // In AnnexOne Desktop its own Settings window (desktop.ts), in a browser the app's download page.
  { title: 'Workspace', items: [desktop ? { href: '/desktop', label: 'Desktop settings', icon: MonitorCog, about: 'This computer: print queue, layouts, printers, scale and updates' } : { href: '/downloads', label: 'AnnexOne Desktop', icon: Printer, about: 'AnnexOne as a Windows app, with instant printing and scales: download and set up' }, ...(canWrite(user.role, 'printing') ? [{ href: '/apis', label: 'Label APIs', icon: Braces, about: 'Your own data for the labels and layouts AnnexOne Desktop prints' }] : []), { href: '/plans', label: 'Plans', icon: BadgeIndianRupee, about: 'What each plan opens, and your own' }, { href: '/changelog', label: 'Changelog', icon: ScrollText, about: 'Every version and what it changed' }, ...(admin ? [{ href: '/team', label: 'Team', icon: ShieldCheck, about: 'Who can sign in and what they do' }, { href: '/activity', label: 'Activity log', icon: History, about: 'Every change, by whom and when' }] : [])] },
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
// given to look at (the Wax Department lands on its own page, not on CAD designs), else its account. Everybody's pages do not count.
export const firstPage = (user: User) => {
 const given = [...menu(user), ...apps(user)].flatMap(s => s.items).filter(i => pageArea(i.href));
 return (given.find(i => canWrite(user.role, pageArea(i.href))) ?? given[0])?.href ?? '/settings?tab=account';
};
// Pages global search finds that neither the sidebar nor More apps lists.
export const searchPages: (MenuItem & { section: string })[] = [{ href: '/marginer', label: 'Cost marginer', icon: Calculator, section: 'Inventory' }];
// Settings tabs: /settings?tab=<value>. Companies (register another, switch) is the owner's alone; settingsTabsFor leaves it out for the rest.
export const settingsTabs = [['business', 'Business', Building2], ['payments', 'Payments', BadgeIndianRupee], ['companies', 'Companies', Building], ['working', 'Metal and weights', Gem], ['notifications', 'Notifications', Bell], ['aes', 'Annex Ecosystem', Network], ['racks', 'Racks', Warehouse], ['printing', 'Printing', Printer], ['io', 'Printing & I/O Devices', Cable], ['labels', 'Labels', Tag], ['account', 'Your account', UserRound], ['devices', 'Devices and safety', MonitorSmartphone]] as const;
// Printing & I/O Devices is AnnexOne Desktop's, which the account's plan may leave out; Payments (PhonePe for payment links) goes with Links.
// Metal and weights is Goods and units for a business with no gold or silver.
const tabNamed = (t: (typeof settingsTabs)[number]) => t[0] === 'working' && gates.industry && gates.industry !== 'jewellery' ? [t[0], 'Goods and units', t[2]] as unknown as typeof t : t;
// A custom role has its own account and devices, and the printing pages when it opens Printing.
const ownTabs = ['account', 'devices'], printTabs = ['printing', 'io', 'labels'];
export const settingsTabsFor = (user: User | null) => settingsTabs.map(tabNamed).filter(([v]) => (!user?.role.includes('{') || ownTabs.includes(v) || (printTabs.includes(v) && canWrite(user.role, 'printing'))) && (v !== 'companies' || user?.role === 'owner') && (v !== 'io' || hasFeature('printing')) && (v !== 'payments' || hasFeature('links')));
