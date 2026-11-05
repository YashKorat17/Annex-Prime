import { Calculator, LayoutDashboard, Building, ChartColumn, ScanLine, Users, Gem, Warehouse, ReceiptText, FileText, Wallet, ShoppingBag, ArrowDownLeft, Coins, FolderOpen, ShieldCheck, DatabaseBackup, History, Settings, Store, Network, HardHat, Hammer, HandCoins, Link2, LifeBuoy, Bell, Building2, Printer, Tag, UserRound, MonitorSmartphone } from '@lucide/svelte';
import { canRead, canWrite, type User } from './types';
// The app's pages as the sidebar lists them; global search finds them by the same names.
export type MenuItem = { href: string; label: string; icon: typeof Users };
// Backups are the root account's alone (one per server, for good); nobody else sees them, owners included.
// The cost marginer is off the sidebar: products open it, and global search still finds it (searchPages).
// Staff do not see what the company spends and pays its people, so those pages and their empty sections stay off the menu.
const hidden: Record<string, string> = { '/employees': 'employees', '/works': 'works', '/wages': 'wages', '/expenses': 'expenses' };
export const menu = (user: User): { title: string; items: MenuItem[] }[] => {
 const admin = ['owner', 'admin'].includes(user.role);
 return [
  { title: '', items: [{ href: '/', label: 'Overview', icon: LayoutDashboard }, { href: '/statistics', label: 'Statistics', icon: ChartColumn }, { href: '/scanner', label: 'Scanner', icon: ScanLine }] },
  { title: 'Sales', items: [{ href: '/customers', label: 'Customers', icon: Users }, { href: '/invoices', label: 'Invoices', icon: ReceiptText }, { href: '/invoices/new?retail', label: 'Retail invoice', icon: Store }, { href: '/estimates', label: 'Estimates', icon: FileText }, { href: '/orders', label: 'Orders', icon: ShoppingBag }, { href: '/payments', label: 'Payments', icon: Wallet }] },
  { title: 'Inventory', items: [{ href: '/products', label: 'Products', icon: Gem }, { href: '/racks', label: 'Racks', icon: Warehouse }, { href: '/metal-stock', label: 'Metal stock', icon: Coins }] },
  { title: 'Work', items: [{ href: '/employees', label: 'Employees', icon: HardHat }, { href: '/works', label: 'Works', icon: Hammer }, { href: '/wages', label: 'Work payments', icon: HandCoins }] },
  { title: 'Finance', items: [{ href: '/expenses', label: 'Expenses', icon: ArrowDownLeft }] },
  { title: 'Annex Ecosystem', items: [{ href: '/aes', label: 'AES invoices', icon: Network }] },
  { title: 'Online', items: [...(canWrite(user.role, 'links') || canWrite(user.role, 'orders') ? [{ href: '/links', label: 'Links', icon: Link2 }] : []), ...(canWrite(user.role, 'customers') ? [{ href: '/care', label: 'Customer care', icon: LifeBuoy }] : [])] },
  { title: 'Workspace', items: [{ href: '/files', label: 'Files', icon: FolderOpen }, ...(admin ? [{ href: '/team', label: 'Team', icon: ShieldCheck }, ...(user.root ? [{ href: '/backups', label: 'Backups', icon: DatabaseBackup }] : []), { href: '/activity', label: 'Activity log', icon: History }] : []), { href: '/settings', label: 'Settings', icon: Settings }] },
 ].map(s => ({ ...s, items: s.items.filter(i => !hidden[i.href] || canRead(user.role, hidden[i.href])) })).filter(s => s.items.length);
};
// Pages global search finds that the sidebar does not list.
export const searchPages: (MenuItem & { section: string })[] = [{ href: '/marginer', label: 'Cost marginer', icon: Calculator, section: 'Inventory' }];
// Settings tabs: /settings?tab=<value>. Companies (register another, switch) is the owner's alone; settingsTabsFor leaves it out for the rest.
export const settingsTabs = [['business', 'Business', Building2], ['companies', 'Companies', Building], ['working', 'Metal and weights', Gem], ['notifications', 'Notifications', Bell], ['aes', 'Annex Ecosystem', Network], ['racks', 'Racks', Warehouse], ['printing', 'Printing', Printer], ['labels', 'Labels', Tag], ['account', 'Your account', UserRound], ['devices', 'Devices', MonitorSmartphone]] as const;
export const settingsTabsFor = (user: User | null) => settingsTabs.filter(([v]) => v !== 'companies' || user?.role === 'owner');
