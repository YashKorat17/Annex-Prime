import { pathKind, type Kind } from './types';
// Every address the web app answers, in one place. App.svelte draws what view() says; router.svelte.ts moves between them.
//
// The public site, open to anyone:          /  /plans  /downloads  /privacy  /terms
// Signing in:                               /login  /register  /forgot-password
// The workspace (signed in; else /login?next=<it>):
//   /                                       the overview (signed out, / is the site's home page)
//   /<module>  /<module>/new  /<module>/<id>  /<module>/<id>/edit   customers, invoices, metal-stock…
//   /payments/new/<invoice id>              a payment against one invoice
//   /aes  /aes/<invoice id>                 Annex Ecosystem
//   /processes  /processes/<product>/<customer, self or stock>
//   /profile  /profile/<company>  /tags/<tag>   business profiles: posts, reels, stories and hashtags (lib/posts.svelte.ts)
//   /reels                                  reels ranked for the business: who it follows, its network, its state, what it watches
//   /chat  /chat/<company>                  messages between businesses on AnnexOne (lib/chat.svelte.ts)
//   /storage                                files and folders
//   /cad                                    the CAD Designer: the designs kept in Storage, with their stones and categories (/wax leads here)
//   /pdf-maker                              brochures of products and CAD designs as PDF (?from=cad opens its designs; /brochure leads here)
//   /apis                                   the company's own data for labels (Label APIs)
//   /settings  /team  /root …               the pages listed in appPages
// Customers' pages (/help, /pay) are another app (main.ts → public/Public.svelte).

export type SitePage = 'home' | 'plans' | 'downloads' | 'privacy' | 'terms';
export const sitePages: Record<string, SitePage> = { '/': 'home', '/plans': 'plans', '/downloads': 'downloads', '/privacy': 'privacy', '/terms': 'terms' };
export const siteTitles: Record<SitePage, string> = { home: 'Business ERP for gold, silver and general trade', plans: 'Plans', downloads: 'Downloads', privacy: 'Privacy', terms: 'Terms' };

export type AuthMode = 'login' | 'register' | 'forgot';
export const authPages: Record<string, AuthMode> = { '/login': 'login', '/register': 'register', '/forgot-password': 'forgot' };
export const authTitles: Record<AuthMode, string> = { login: 'Sign in', register: 'Create account', forgot: 'Reset password' };

// Other spellings of a page, and addresses it had before: the address bar is put right, so each page has one address.
const aliases: Record<string, string> = {
 '/home': '/', '/index.html': '/', '/dashboard': '/', '/overview': '/', '/pricing': '/plans', '/download': '/downloads',
 '/privacy-policy': '/privacy', '/terms-of-service': '/terms', '/signin': '/login', '/sign-in': '/login', '/signup': '/register',
 '/sign-up': '/register', '/forgot': '/forgot-password', '/reset-password': '/forgot-password', '/commodities': '/metal-stock',
 '/statistics': '/ai', '/wax': '/cad', '/brochure': '/pdf-maker', '/brochures': '/pdf-maker',
};

// Pages of the workspace that are not a module's records.
export const appPages = ['reels', 'scanner', 'backups', 'team', 'activity', 'settings', 'storage', 'cad', 'pdf-maker', 'care', 'marginer', 'processes', 'melting', 'apps', 'reminders', 'planner', 'ai', 'predictions', 'liverates', 'root', 'changelog', 'apis'] as const;
export type AppPage = (typeof appPages)[number];
export const pageTitles: Record<AppPage | 'aes' | 'chat' | 'profile' | 'tag', string> = { reels: 'Reels', profile: 'Profile', tag: 'Hashtag', chat: 'Messages', scanner: 'Scanner', backups: 'Backups', team: 'Team', activity: 'Activity log', settings: 'Settings', aes: 'Annex Ecosystem', storage: 'Storage', cad: 'CAD Designer', 'pdf-maker': 'PDF Maker', care: 'Customer care', marginer: 'Cost marginer', processes: 'Processes', melting: 'Melting Process', apps: 'More apps', reminders: 'Annex Reminder', planner: 'Planner', ai: 'AI insights', predictions: 'Predictions', liverates: 'Live rates', root: 'Root console', changelog: 'Changelog', apis: 'Label APIs' };

export type View =
 | { page: 'overview' | 'missing' | AppPage }
 | { page: 'site'; site: Exclude<SitePage, 'home'> }
 | { page: 'list'; kind: Kind }
 | { page: 'form'; kind: Kind; id?: string; invoice?: string }
 | { page: 'detail'; kind: Kind; id: string }
 | { page: 'generate-code'; kind: 'products'; id: string }
 | { page: 'aes'; bill?: string }
 | { page: 'process'; product: string; customer: string }
 | { page: 'chat'; with?: string }
 | { page: 'profile'; tid?: string }
 | { page: 'tag'; tag: string };

// The one address of a path: no trailing or doubled slashes, aliases put right. Returns '' when it already is.
export function canonical(path: string) {
 let p = ('/' + path.split('/').filter(Boolean).join('/'));
 const [first, ...rest] = p.split('/').filter(Boolean);
 const alias = aliases[`/${first ?? ''}`.toLowerCase()];
 if (alias && (!rest.length || alias !== '/')) p = alias === '/' ? '/' : alias + (rest.length ? '/' + rest.join('/') : '');
 return p === path ? '' : p;
}

// What a path shows to someone signed in. Anything not listed is missing (a 404), never a guess.
export function view(path: string): View {
 const [a, b, c, d] = path.split('/').filter(Boolean);
 if (!a) return { page: 'overview' };
 const site = sitePages['/' + a];
 if (site && site !== 'home') return b ? { page: 'missing' } : { page: 'site', site };
 if (a === 'aes') return c ? { page: 'missing' } : { page: 'aes', bill: b };
 if (a === 'profile') return c ? { page: 'missing' } : { page: 'profile', tid: b };
 if (a === 'tags') return !b || c ? { page: 'missing' } : { page: 'tag', tag: decodeURIComponent(b).toLowerCase() };
 if (a === 'processes' && b) return d ? { page: 'missing' } : { page: 'process', product: b, customer: c || 'stock' };
 if (a === 'chat') return c ? { page: 'missing' } : { page: 'chat', with: b };
 const kind = pathKind(a);
 if (kind) {
  if (!b) return { page: 'list', kind };
  if (b === 'new') return d || (c && kind !== 'payments') ? { page: 'missing' } : { page: 'form', kind, invoice: c };
  if (!c) return { page: 'detail', kind, id: b };
  if (kind === 'products' && c === 'generate-code' && !d) return { page: 'generate-code', kind: 'products', id: b };
  return c === 'edit' && !d ? { page: 'form', kind, id: b } : { page: 'missing' };
 }
 return (appPages as readonly string[]).includes(a) && !b ? { page: a as AppPage } : { page: 'missing' };
}

// A path someone signed out may open: the site and the sign-in pages. A workspace path sends them to sign in first; an unknown
// one is the site's "not found".
export const isSitePath = (path: string) => path in sitePages;
export const isWorkspacePath = (path: string) => !isSitePath(path) && !(path in authPages) && view(path).page !== 'missing';

// Where to go after signing in: next when it is a path of this app (not //other.site or /\other.site), else the overview.
export const nextPath = (next: string | null) => next && /^\/(?![/\\])/.test(next) ? next : '/';
