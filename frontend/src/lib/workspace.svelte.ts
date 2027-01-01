import { untrack } from 'svelte';
import { metalKey } from './early';
import { stopIdle, watchIdle } from './idle';
import { api, clearSessionHint, keepSession, sendFile, setAuth, loadWorkspace, loadChanges, loadKinds, searchRecords, sessionEnded, prepareImage, tabId, getApiLabels, getPrintingDevices, type AuthResponse, type ListCursors, type Reply } from './api';
import { prove, deviceKey, publicKey } from './devicekey';
import { printing } from './printready.svelte';
import { forgetPlaces } from './touch.svelte';
import { setCodeLook } from './codes';
import { fileSent, hearing } from './waiting.svelte';
import type { Restoring } from './backups.svelte';
import type { LogoFit } from './logofit';
import type { BillHints } from './picks';
import type { Hold, Holds } from './onhold';
import type { RetailBuyer } from './retailbuyers';
import { canRead, canWrite, setAccess, hasFeature, inMetal, metalSetting, normalize, normalizeSettlement, settingsOf, setWeightFormat, setFineSteps, type AesInvoice, type Contact, type ContactImport, type ContactInput, type ContactTag, type ContactTidy, type GSTSetup, type Marginer, type EmployeeCost, type WorkTemplate, type RangeGroup, type Process, type ProcessStatus, type ProcessStep, type ProcessType, type AesMatch, type BulkEdit, type Devices, type ERPRecord, type Kind, type Link, type LinkInput, type Metal, type Notice, type SafetyReport, type Settlement, type TaggedContact, type Ticket, type WebOrder, type Workspace, type User, type Company, type Backup, type PrintSettings, type PrintRoutes, type Settings, type Firm, type RecordPage, type Reminder, type ReminderInput, type Planner, type PlannerInput, type AesJob, type Access, type Problem, type PrintingDevice } from './types';
const quiet = (p: Promise<unknown>) => { p.catch(() => { /* the next change or reload catches up */ }); };
// What a save sends: the record as the form made it, without the flag this page alone sets on a record it just deleted.
const body = (r: ERPRecord) => ({ ...r, is_delete: undefined });
const noCompany = (): Company => ({ id:'', name:'', slug:'', currency:'INR' });
// The header switch's choice lasts for this tab; a new tab opens in the company's metal (Settings).
const savedMetal = (): Metal | null => { try { return sessionStorage.getItem(metalKey); } catch { return null; } };
// How long the lists go on deltas before one whole load (see WorkspaceStore.load).
const wholeEvery = 10 * 60_000;
// merged applies a delta to the lists: a changed record replaces its old copy (a new one goes first, as put does), a gone one
// (deleted or settled) leaves, and the records that name a changed party, product or rack show its new name, as the API's
// withNames writes them on a whole load.
function merged(records: ERPRecord[], changed: ERPRecord[], gone: string[]): ERPRecord[] {
 if (!changed.length && !gone.length) return records;
 const drop = new Set(gone), fresh = new Map(changed.map(r => [r.id, r]));
 const kept: ERPRecord[] = [];
 for (const r of records) {
  if (drop.has(r.id)) continue;
  const f = fresh.get(r.id);
  if (f) fresh.delete(r.id);
  kept.push(f ?? r);
 }
 const all = [...fresh.values(), ...kept];
 const names = new Map<string, string>(), racks = new Map<string, string>();
 for (const r of changed) if (r.kind === 'racks') racks.set(r.id, r.name); else if (r.kind === 'customers' || r.kind === 'employees' || r.kind === 'products') names.set(r.id, r.name);
 if (!names.size && !racks.size) return all;
 return all.map(r => {
  const party = r.kind !== 'retail' && r.customerId ? names.get(r.customerId) : undefined;
  const lines = r.lines.some(l => names.has(l.productId) || racks.has(l.rackId));
  const items = r.rackItems.some(i => names.has(i.productId));
  if (party === undefined && !lines && !items) return r;
  return { ...r, ...(party !== undefined ? { customerName: party } : {}),
   ...(lines ? { lines: r.lines.map(l => ({ ...l, description: names.get(l.productId) ?? l.description, rackName: racks.get(l.rackId) ?? l.rackName })) } : {}),
   ...(items ? { rackItems: r.rackItems.map(i => ({ ...i, productName: names.get(i.productId) ?? i.productName })) } : {}) };
 });
}
// Everything comes from the API; each change refreshes the workspace and returns the API's message.
// Saves and deletes show their record at once and reload the rest in the background.
export class WorkspaceStore {
 data = $state<Workspace>({ records:[], team:[] });
 records = $derived(this.data.records.filter(r=>!r.is_delete));
 // The metal the app works in: the company's (Settings), or the header switch's choice for this tab; lists show only its records.
 metal = $state<Metal>(savedMetal() ?? 'Gold');
 view = $derived(this.records.filter(r=>inMetal(r, this.metal)));
 setMetal(metal: Metal) { if (this.settings.oneMetal || !this.settings.metals.some(m => m.name === metal)) return; this.metal = metal; setWeightFormat(metalSetting(this.settings, metal)); try { sessionStorage.setItem(metalKey, metal); } catch { /* no storage */ } }
 // Weights show the decimals and unit of the metal the app works in; App re-renders the page when this changes.
 weightFormat = $derived.by(() => { const m = metalSetting(this.settings, this.metal); return `${m.decimals}${m.unit}`; });
 // Every company the API returns passes here, so its weight decimals and metal apply at once.
 // A saved choice of a metal that was since removed falls back to the company's.
 private setCompany(c: Company) { this.company = c; setCodeLook(c.print?.codes, c.print?.pdf?.own ? c.print.pdf.codes : undefined); const s = settingsOf(c), saved = savedMetal(); this.metal = !s.oneMetal && saved && s.metals.some(m => m.name === saved) ? saved : s.metal; setWeightFormat(metalSetting(s, this.metal)); setFineSteps(s); }
 devices = $state<Devices | null>(null);
 printingDevices = $state<PrintingDevice[]>([]);
 backups = $state<Backup[]>([]);
 // The S3 bucket the daily database backup goes to; blank keeps it on the server.
 backupBucket = $state('');
 aes = $state<AesInvoice[]>([]);
 aesMatches = $state<AesMatch[]>([]);
 // Processes other companies on AnnexOne make for this one (it is their customer on AES): pending, in process or done, and their cost.
 aesJobs = $state<AesJob[]>([]);
 notices = $state<Notice[]>([]);
 archivedNotices = $state<Notice[]>([]);
 tickets = $state<Ticket[]>([]);
 // Annex Reminder: payments to remember, soonest first; loaded at sign-in for those who see finance (Overview shows the due ones).
 reminders = $state<Reminder[]>([]);
 // Planner: the company's planners, the latest changed first; loaded when the page opens. Milestones keep reminders above.
 planners = $state<Planner[]>([]);
 // The tags of the Contacts page, by name; loaded when it opens.
 contactTags = $state<ContactTag[]>([]);
 user = $state<User | null>(null);
 // The root account of the whole server (ROOT_EMAIL): it alone sees backups, which hold the entire database, and the root console.
 root = $state(false);
 // master: this page is the master console (master.ts), whose API has the root console, backups and devices alone: nothing else loads.
 master = false;
 // What the account's plan opens and whether root suspended it (root console); hasFeature reads the same.
 access = $state<Access | null>(null);
 // The company's problem reports to AnnexOne (Customer care → Problems), or the person's own.
 problems = $state<Problem[]>([]);
 company = $state<Company>(noCompany());
 // The firms of an owner's account (empty for team members): switching works in another firm in every tab of this browser.
 firms = $state<Firm[]>([]);
 // AnnexOne's product categories (root console → Categories): product forms pick from them.
 categories = $state<string[]>([]);
 // What a gram (or a piece) of each category costs, in paise: the cost of its products with no purchase rate of their own.
 // It comes with the categories, and only for who reads products.
 categoryPrices = $state<Record<string, number>>({});
 // The company a switch waits on (FirmUnlock): every switch asks for the M-Pin this device keeps for it, or for the registered
 // company the account's password; a company not on this device is added under Settings → Devices first.
 unlocking = $state<Firm | null>(null);
 settings = $derived(settingsOf(this.company));
 // Why the workspace last failed to load; blank once a load works. A list that fails (a server older than this
 // page, a busy or restarting server) keeps the person signed in: the page says so and loads again later.
 loadError = $state('');
 recordsLoaded = $state(false);
 // Lists load when a page needs them (need), not all at sign-in: the overview and the list pages ask the server for one
 // page at a time, so signing in downloads no whole list, and a list nobody opens never downloads. A list once loaded
 // stays and catches up with deltas. v1.72: racks no longer load at sign-in either; the header's low rack alerts ask
 // the server for the low racks alone (/page/racks?filter=low).
 loadedKinds = $state<Kind[]>([]);
 // Moves after every load and catch-up, so a page showing records fetched for it (a record's page: /related) fetches them again.
 refreshed = $state(0);
 /** Keeps records a page fetched for itself (a record and what its page reads), until their whole lists load. */
 absorb(rows: ERPRecord[]) { if (rows.length) this.data = { ...this.data, records: merged(this.data.records, rows.map(normalize), []) }; }
 // The open record's page (v2.09): the record and its party whole, which are among the lists too, and beside them cut rows (part) of the
 // records the page shows. Those stay here, never among the lists, where a form or a save would take one for the whole record.
 page = $state.raw<RecordPage | null>(null);
 /** What a record's page reads: its cut rows as the server listed them, then every whole record in memory. */
 near = $derived.by(() => {
  const beside = this.page?.beside;
  if (!beside?.length) return this.records;
  // A list that is in memory whole is kept current: its row, with everything on it, stands in for the cut one.
  const whole = new Map(this.records.filter(r => this.loadedKinds.includes(r.kind)).map(r => [r.id, r]));
  const rows = beside.map(r => whole.get(r.id) ?? r), shown = new Set(rows.map(r => r.id));
  return [...rows, ...this.records.filter(r => !shown.has(r.id))];
 });
 // The pages answered last, by address. One opened again (Back, most of all) shows at once from here while the server says whether
 // anything on it changed (had), and then sends only that.
 private pages = new Map<string, RecordPage>();
 private pageKey = '';
 private asks = 0;
 private answered = 0;
 private async askPage(key: string): Promise<RecordPage> {
  const held = this.pages.get(key), turn = this.turn;
  const r = await api<{ same?: boolean; tag: string; data: Omit<RecordPage, 'tag'> }>(`/related/${key}${held ? `?had=${held.tag}` : ''}`);
  const page = r.same && held ? held : { tag: r.tag, record: normalize(r.data.record), related: r.data.related.map(normalize), beside: r.data.beside.map(normalize), sums: r.data.sums ?? {} };
  if (turn === this.turn) { this.pages.delete(key); this.pages.set(key, page); if (this.pages.size > 30) this.pages.delete(this.pages.keys().next().value!); }
  return page;
 }
 // Pages asked for before they are opened (ahead.ts), each good for the next opening alone, a few seconds and until the next catch-up:
 // whatever was saved since may have changed it.
 private early = new Map<string, { at: number; stamp: number; ask: Promise<RecordPage> }>();
 private earlyFor(key: string) { const e = this.early.get(key); return e && e.stamp === this.refreshed && Date.now() - e.at < 8000 ? e.ask : undefined; }
 /** Asks for a record's page that is about to be opened; openPage then takes this answer. */
 readyPage(key: string) {
  if (key === this.pageKey || this.earlyFor(key)) return;
  const ask = this.askPage(key);
  // One that fails is asked for again, and says why, when the page is opened.
  ask.catch(() => { if (this.early.get(key)?.ask === ask) this.early.delete(key); });
  this.early.set(key, { at: Date.now(), stamp: this.refreshed, ask });
  if (this.early.size > 12) this.early.delete(this.early.keys().next().value!);
 }
 /** Loads what a record's page shows ("customers/<id>"), from memory first; '' closes the page. A record that is gone leaves the lists
  * and throws the API's 404. */
 async openPage(key: string) {
  if (this.pageKey !== key) {
   this.pageKey = key;
   const held = this.pages.get(key), now = held && this.data.records.find(r => r.id === held.record.id);
   // A record saved since then shows as it is now, and waits for what goes with it.
   this.page = held && (!now || now.rev === held.record.rev) ? held : null;
   if (held && !now) this.absorb([held.record]);
  }
  if (!key) return;
  const turn = this.turn, ask = ++this.asks;
  try {
   const before = this.pages.get(key), early = this.earlyFor(key);
   this.early.delete(key);
   const page = await (early ?? this.askPage(key));
   // Another page is open by now, or a later question was answered first.
   if (turn !== this.turn || this.pageKey !== key || ask < this.answered) return;
   this.answered = ask;
   // An answer that changed nothing leaves the lists alone, unless this tab holds another version of a record on it.
   const rows = [page.record, ...page.related];
   if (page !== before || rows.some(r => this.data.records.find(x => x.id === r.id)?.rev !== r.rev)) this.absorb(rows);
   this.page = page;
  } catch (e) {
   if (turn === this.turn && (e as { status?: number }).status === 404) { const id = key.split('/')[1]; this.pages.delete(key); this.data = { ...this.data, records: this.data.records.filter(r => r.id !== id) }; if (this.pageKey === key) this.page = null; }
   throw e;
  }
 }
 // A whole record that came in, or one that went, takes the place of its cut row on the page until the page's next answer.
 private replaced(ids: string[]) { const p = this.page, out = new Set(ids); if (p?.beside.some(r => out.has(r.id))) this.page = { ...p, beside: p.beside.filter(r => !out.has(r.id)) }; }
 // The statements opened last, by customer and metal, asked again as pages are.
 private statements = new Map<string, { tag: string; record: ERPRecord; rows: ERPRecord[] }>();
 /** A customer's statement in a metal: the customer whole and what it is made of (their bills, payments and works charged to them).
  * Asked for when a statement is opened, printed or sent, never with the customer's page. */
 async statementOf(id: string, metal: Metal = this.metal) {
  const key = `${id}/${metal}`, held = this.statements.get(key), turn = this.turn;
  const r = await api<{ same?: boolean; tag: string; data: { record: ERPRecord; rows: ERPRecord[] } }>(`/related/customers/${id}/statement?metal=${encodeURIComponent(metal)}${held ? `&had=${held.tag}` : ''}`);
  const s = r.same && held ? held : { tag: r.tag, record: normalize(r.data.record), rows: r.data.rows.map(normalize) };
  if (turn === this.turn) { this.statements.delete(key); this.statements.set(key, s); if (this.statements.size > 6) this.statements.delete(this.statements.keys().next().value!); }
  return s;
 }
 // What a form suggests from the bills before it, which the server reads for it (/page/<kind>/hints): kept, so the next form opens with
 // the last answer while a new one comes.
 private hinted = new Map<string, BillHints>();
 /** The last answer of hints, at once. */
 knownHints(metal: Metal, customer = ''): BillHints { return this.hinted.get(`${metal}/${customer}`) ?? { rates: {}, billed: {} }; }
 /** The rates each product was last billed at in a metal, newest first, and how many bill lines it is on; with a customer, those of
  * their bills alone. except: the bill being edited. exact asks for the third decimal of a rate, which a page from before v2.36 cannot take. */
 async hints(kind: Kind, metal: Metal, customer = '', except = '') {
  const turn = this.turn, h = (await api<Reply<BillHints>>(`/page/${kind}/hints?${new URLSearchParams({ metal, customer, except, exact: '1' })}`)).data;
  if (turn === this.turn) { if (this.hinted.size > 40) this.hinted.clear(); this.hinted.set(`${metal}/${customer}`, h); }
  return h;
 }
 // The answers to a work's form (workform.svelte.ts), by their addresses, asked again as pages are: with the tag of the one held, so one
 // that did not change is not sent again. n: which question it answers, as an earlier one may be answered later.
 private answers = new Map<string, { n: number; tag: string; data: unknown }>();
 private questions = 0;
 /** The last answer to this address, at once, if there was one. */
 knownAnswer<T>(path: string) { return this.answers.get(path)?.data as T | undefined; }
 async answerOf<T>(path: string): Promise<T> {
  const held = this.answers.get(path), turn = this.turn, n = ++this.questions;
  const r = await api<{ same?: boolean; tag: string; data: T }>(`${path}${held ? `&had=${held.tag}` : ''}`), later = this.answers.get(path);
  if (later && later.n > n) return later.data as T;
  const data = r.same && held ? held.data as T : r.data;
  if (turn === this.turn) { this.answers.delete(path); this.answers.set(path, { n, tag: r.tag, data }); if (this.answers.size > 40) this.answers.delete(this.answers.keys().next().value!); }
  return data;
 }
 // Products on hold (v2.20, onhold.ts): what pending invoices and works would move, by metal and product. The pages that list or pick
 // products ask for it, again after each reload, and the server then sends it only when it changed.
 holds = $state.raw<Record<string, Holds>>({});
 private holdTags = new Map<string, string>();
 async loadHolds(metal: Metal) {
  if (!canRead(this.user?.role ?? '', 'products')) return;
  const turn = this.turn, r = await api<{ same?: boolean; tag: string; data: Holds }>(`/page/products/pending?${new URLSearchParams({ metal, had: this.holdTags.get(metal) ?? '' })}`);
  if (turn !== this.turn || r.same) return;
  this.holdTags.set(metal, r.tag); this.holds = { ...this.holds, [metal]: r.data };
 }
 /** What is held of a product; none when nothing pending names it. */
 holdOf(p: Pick<ERPRecord, 'id' | 'metal'>): Hold | undefined { return this.holds[p.metal]?.[p.id]; }
 /** A party's bills in a metal with something still to pay, for a payment that names one; also: the bill a saved payment is on. */
 async unpaidOf(customer: string, metal: Metal, also = '') { return (await api<Reply<ERPRecord[]>>(`/related/customers/${customer}/unpaid?${new URLSearchParams({ metal, also })}`)).data.map(normalize); }
 /** The retail counter's earlier buyers, read back from its bills by the server; except: the bill being edited. */
 async retailBuyers(except = '') { return (await api<Reply<RetailBuyer[]>>(`/page/retail/buyers${except ? `?except=${except}` : ''}`)).data; }
 /** What a print, a PDF or a label of a record reads: the record whole and the others on its papers. A list's row asks this first, as
  * a list holds only what its table shows. */
 async papers(r: Pick<ERPRecord, 'kind' | 'id'>, metal: Metal = this.metal): Promise<{ record: ERPRecord; records: ERPRecord[] }> {
  if (r.kind === 'customers') { const s = await this.statementOf(r.id, metal); return { record: s.record, records: [...s.rows, s.record] }; }
  const p = await this.askPage(`${r.kind}/${r.id}`);
  return { record: p.record, records: [...p.beside, p.record, ...p.related] };
 }
 private wanted = new Set<Kind>();
 private pendingKinds = new Map<Kind, Promise<void>>();
 /** Whether every list of `which` this person can read is in memory. */
 has(which: readonly Kind[]) { const role = this.user?.role ?? ''; return which.every(k => !canRead(role, k) || this.loadedKinds.includes(k)); }
 /** Loads the lists of `which` not in memory yet (each once, however many pages ask) and keeps them from then on. */
 async need(which: readonly Kind[]) {
  const role = this.user?.role ?? '', turn = this.turn;
  const missing = which.filter(k => canRead(role, k) && !this.loadedKinds.includes(k));
  missing.forEach(k => this.wanted.add(k));
  // A whole load in flight brings what was wanted when it began; what it leaves out loads after it. A catch-up is not waited for: it goes
  // round again as long as colleagues save something, and through somebody's import every page that needed a list stood empty.
  if (this.bringing) await this.bringing;
  const todo = missing.filter(k => !this.loadedKinds.includes(k) && !this.pendingKinds.has(k));
  if (todo.length && this.user && turn === this.turn) {
   const had = untrack(() => new Set(this.data.records));
   const run: Promise<void> = loadKinds(role, todo).then(({ records, cursors }) => {
    if (turn !== this.turn) return;
    const fresh = todo.filter(k => !this.loadedKinds.includes(k));
    // The list is whole: a row of its kind that a page fetched for itself earlier, and that is not in it, is gone. One that came
    // into memory while the list was on its way (a customer saved a moment ago) may be newer than the list, and stays as it is.
    const got = new Set(records.map(r => r.id)), since = new Set(this.data.records.filter(r => !had.has(r)).map(r => r.id));
    this.data = { ...this.data, records: merged(this.data.records.filter(r => !fresh.includes(r.kind) || got.has(r.id) || since.has(r.id)), records.filter(r => fresh.includes(r.kind) && !since.has(r.id)), []) };
    this.cursors = { ...(this.cursors ?? {}), ...Object.fromEntries(fresh.map(k => [k, cursors[k]])) };
    this.loadedKinds = [...this.loadedKinds, ...fresh];
   }).finally(() => todo.forEach(k => { if (this.pendingKinds.get(k) === run) this.pendingKinds.delete(k); }));
   todo.forEach(k => this.pendingKinds.set(k, run));
  }
  await Promise.all(missing.map(k => this.pendingKinds.get(k)).filter(Boolean));
 }
 private knownAuth: { company: Company; firms: Firm[] } | null = null;
 // Opening the app: only the API's "not signed in" (401) shows the sign-in page. Any other failure is thrown,
 // so the page can say the server is not answering and offer to try again.
 async init() {
  let auth: AuthResponse;
  try { auth = await api<AuthResponse>('/auth/me'); }
  catch (e) { if ((e as { status?: number }).status === 401) { clearSessionHint(); return; } throw e; }
  await this.authenticate(auth);
 }
 // The plan's access is set before the person, so the first page already hides what the plan leaves out. A suspended account loads
 // nothing more: its page says why and offers to report a problem.
 async authenticate(auth: AuthResponse) { setAuth(auth); this.access = auth.access ?? null; setAccess(this.access); this.user = auth.user; this.root = !!auth.root; this.firms = auth.firms ?? []; this.unlocking = (auth.resume && this.firms.find(f => f.id === auth.resume)) || null; this.setCompany(auth.company); this.listen(); watchIdle(keepSession, () => void this.idleOut()); if (this.master) return; this.knownAuth = { company: auth.company, firms: this.firms }; if (auth.user.role === 'owner') quiet(this.loadPrivacyRequests()); else this.privacyRequests = []; if (this.access?.suspended) return; quiet(this.loadCategories()); if (canRead(auth.user.role, 'expenses') && hasFeature('reminders')) quiet(this.loadReminders()); void this.refresh().catch(() => { /* loadError says why */ }); }
 // The page starts afresh in the company: its own records, metals, live updates and lists. Every switch asks first (unlock): the
 // company's M-Pin on this device, signed with the device key, or the account's password for the registered company and for a
 // company not on this device yet. Opened with the password while not on this device, the company goes on to Devices to add its M-Pin.
 async switchFirm(id: string, unlock?: { password?: string; mpin?: string }) {
  if (id === this.company.id) return;
  const firm = this.firms.find(f => f.id === id);
  if (!unlock) { this.unlocking = firm ?? null; return; }
  const body = unlock.mpin ? { mpin: unlock.mpin, ...(await prove('switch', id)) } : { password: unlock.password };
  try { await api<AuthResponse>(`/firms/${id}/switch`, 'POST', body); }
  catch (e) {
   // Its M-Pin is gone from this device (removed, expired, wiped after wrong tries): the dialog now offers to add it again.
   const status = (e as { status?: number }).status;
   if (status === 404 || status === 410) { await this.loadFirms().catch(() => {}); const now = this.firms.find(f => f.id === id); if (now && this.unlocking?.id === id) this.unlocking = now; }
   throw e;
  }
  this.unlocking = null;
  try { sessionStorage.removeItem(metalKey); } catch { /* no storage */ }
  location.assign(unlock.password && firm && !firm.pin && !firm.main ? `/settings?tab=devices&add=${encodeURIComponent(id)}` : '/');
 }
 async loadFirms() { this.firms = (await api<Reply<Firm[]>>('/firms')).data; }
 // Deleting one of the account's companies: the password emails a code; the password and the code delete it for good.
 deleteFirmCode(id: string, password: string) { return api<Reply>(`/firms/${id}/delete`, 'POST', { password }); }
 async deleteFirm(id: string, password: string, code: string) { const reply = await api<Reply>(`/firms/${id}/delete`, 'POST', { password, code }); await this.loadFirms(); return reply; }
 async loadCategories() {
  const reply = await api<Reply<string[]> & { trending?: Record<string, Record<string, number>>; prices?: Record<string, number> }>('/categories');
  this.categories = reply.data ?? []; this.categoryPrices = reply.prices ?? {};
  if (reply.trending) this.company = { ...this.company, trendingCategories: reply.trending };
 }
 // Root alone (the API checks): the list in its order.
 // prices: what a gram (or a piece) of each costs, in paise; left out, those kept stay.
 async saveCategories(list: string[], colors: Record<string, string> = this.company.categoryColors ?? {}, prices?: Record<string, number>) {
  const reply = await api<Reply<string[]>>('/categories', 'PUT', { categories: list, colors, ...(prices ? { prices } : {}) });
  if (prices) this.categoryPrices = prices;
  const saved = reply.data ?? list;
  this.categories = saved;
  const kept: Record<string, string> = {};
  for (const name of saved) {
   const c = colors[name] ?? Object.entries(colors).find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1];
   if (c) kept[name] = c;
  }
  this.company = { ...this.company, categoryColors: kept };
  return reply;
 }
 // Registering a company is two steps (settings.rs): the details, what it works in and its password email a code; with the code they register it.
 async addFirm(input: Record<string, string | GSTSetup>) { const reply = await api<Reply<Company | null>>('/firms', 'POST', input); if (reply.data) await this.loadFirms(); return reply; }
 // The latest decisions of the sign-in risk check on this account (Settings → Devices).
 // Live updates: the API names each list another tab, device or person changed (records, files, links…) and
 // this tab reloads it, so every table stays current without a refresh. changes counts them per list, for
 // components that load their own (notifications). Lists a page loads itself reload only once it opened them.
 changes = $state<Record<string, number>>({});
 privacyRequests = $state<{ id: string; companyId: string; companyName: string; deviceRef: string; deviceName: string; at: string }[]>([]);
 async loadPrivacyRequests() {
  if (this.user?.role !== 'owner') { this.privacyRequests = []; return; }
  const turn = this.turn, asked = (await api<Reply<typeof this.privacyRequests>>('/privacy/requests')).data ?? [];
  if (turn === this.turn) this.privacyRequests = asked;
 }
 async decidePrivacyRequest(id: string, decision: 'accept' | 'block') {
  const r = await api<Reply>(`/privacy/requests/${id}/decide`, 'POST', { decision });
  this.privacyRequests = this.privacyRequests.filter(x => x.id !== id);
  if (this.opened.has('devices')) quiet(this.loadDevices());
  return r;
 }
 private opened = new Set<string>();
 private events: EventSource | null = null;
 private listen() {
  this.events?.close();
  const events = this.events = new EventSource('/api/live');
  let dropped = false;
  events.onerror = () => {
   dropped = true; hearing(false);
   // The browser retries a dropped stream by itself, but not a refused one (session ended, server restarted).
   if (events.readyState === EventSource.CLOSED) setTimeout(() => { if (this.user && this.events === events) { this.listen(); this.sync(); } }, 5000);
  };
  // Whatever changed while the stream was down comes with one reload: a delta, as every save stamps when it was made, so
  // a server restart does not make every open tab load every record at once.
  events.onopen = () => { hearing(true); if (dropped) { dropped = false; this.reload('all', false); } };
  events.onmessage = e => {
   try {
    const { area, tab } = JSON.parse(e.data);
    // A file one of the company's pages asked for was sent whole, or cut short: only that page knows it by this name.
    if (area === 'downloaded' || area === 'download-cut') { fileSent(tab, area === 'downloaded'); return; }
    if (tab !== tabId) this.reload(area, area === 'all', tab);
   } catch { /* not an update */ }
  };
 }
 private reload(area: string, whole = area === 'all', tab = '') {
  if (area === 'signed-out') return sessionEnded();
  // Root gave the account another plan, ended it or suspended it: the page starts again with what it opens now.
  if (area === 'access') { void import('$lib/toast').then(({ toast }) => toast.info('Your AnnexOne plan changed. Reloading…')); setTimeout(() => location.reload(), 1500); return; }
  // The person's role, or what it opens, changed (Team): the page starts again with what it opens now.
  if (area === 'role') { if (tab && (tab === this.user?.id || tab === this.user?.roleId)) { void import('$lib/toast').then(({ toast }) => toast.info('Your role changed. Reloading…')); setTimeout(() => location.reload(), 1500); } return; }
  this.changes[area] = (this.changes[area] ?? 0) + 1;
  const all = area === 'all', is = (...areas: string[]) => all || areas.includes(area);
  // A restore replaced everything, records with older stamps among them: the lists load whole.
  if (whole) this.whole = true;
  const opened = (name: string, load: () => Promise<unknown>) => { if (this.opened.has(name)) quiet(load()); };
  if (is('records', 'settlements', 'company', 'aes')) quiet(this.refresh());
  if (is('team', 'roles')) opened('team', () => this.loadTeam());
  if (is('backups')) opened('backups', () => this.loadBackups());
  if (is('care', 'notices')) opened('tickets', () => this.loadTickets());
  if (is('aes', 'notices')) opened('aes', () => this.loadAes());
  if (is('devices')) opened('devices', () => this.loadDevices());
  if (is('priv-requests', 'devices') && this.user?.role === 'owner') quiet(this.loadPrivacyRequests());
  // An order's or a milestone's reminder changes with it; a reminder marked done ticks its milestone.
  if (is('reminders', 'records', 'planner')) opened('reminders', () => this.loadReminders());
  if (is('planner', 'reminders')) opened('planners', () => this.loadPlanners());
  if (is('contacts')) opened('contacts', () => this.loadContactTags());
  if (is('problems', 'notices')) opened('problems', () => this.loadProblems());
  if (is('printing')) { quiet(this.loadPrintingDevices()); quiet(this.loadLabels()); }
 }
 // One reload at a time: every save reloads the workspace, so saves in a row share the next reload.
 private loading: Promise<void> | null = null;
 private again = false;
 // The whole load under way, if there is one. It ends once its lists are in memory (or did not come), not with the catch-ups after it.
 private bringing: Promise<void> | null = null;
 private loadedAt = 0;
 // The lists load whole once; after that a reload asks each only for what changed since (loadChanges), so a save, a live
 // update or a click fetches a few records instead of every record of every kind. They load whole again after a restore or a
 // dropped live stream (whole), when a list changed past what a delta holds, and every wholeEvery, should a change have
 // slipped past its stamp.
 private cursors: ListCursors | null = null;
 private whole = false;
 private wholeAt = 0;
 // Live updates bring other tabs' and devices' changes; as a fallback the app also reloads when a form is
 // opened (a click), at most every 5 seconds. Focus, hover and the tab coming into view load nothing.
 sync() { if (Date.now() - this.loadedAt > 5000) this.refresh().catch(() => { /* the next reload catches up */ }); }
 refresh(): Promise<void> {
  if (this.loading) { this.again = true; return this.loading; }
  const run: Promise<void> = this.load().finally(() => { if (this.loading === run) this.loading = null; });
  return this.loading = run;
 }
 // turn counts the sign-outs of this tab. A load begun before one is dropped when it answers: its lists are of the person who
 // left, and by then somebody else may be signed in.
 private turn = 0;
 private async load() {
  do {
   this.again = false;
   if (!this.user) return;
   const turn = this.turn;
   this.loadedAt = Date.now();
   const role = this.user.role, cursors = this.cursors;
   const whole = !cursors || this.whole || Date.now() - this.wholeAt > wholeEvery;
   this.whole = false;
   let landed = () => { /* a catch-up: nobody waits for it */ };
   try {
    const delta = whole ? null : await loadChanges(role, cursors);
    if (turn !== this.turn) return;
    if (delta) {
     this.data = { ...this.data, records: merged(this.data.records, delta.changed, delta.gone) };
     this.replaced([...delta.changed.map(r => r.id), ...delta.gone]);
     // Beside them stay the cursors of lists that loaded while this catch-up ran (a form just opened): without theirs, those
     // lists would never be asked what changed again, and a customer added elsewhere stayed out of the form until a reload.
     this.cursors = { ...(this.cursors ?? {}), ...delta.cursors }; this.firms = delta.firms; this.setCompany(delta.company);
    } else {
     const all: Promise<void> = new Promise(done => { landed = () => { if (this.bringing === all) this.bringing = null; done(); }; });
     this.bringing = all;
     const known = this.knownAuth;
     this.knownAuth = null;
     const want = [...this.wanted];
     const { company, firms, cursors: next, records } = await loadWorkspace(role, known ?? undefined, want);
     if (turn !== this.turn) return;
     // Records of lists nobody loaded (a record's page fetched them) stay until their page asks for them again.
     this.data = { ...this.data, records: [...records, ...this.data.records.filter(r => !want.includes(r.kind) && !r.is_delete)] }; this.cursors = next; this.wholeAt = Date.now(); this.firms = firms; this.setCompany(company);
     this.loadedKinds = want.filter(k => canRead(role, k));
     // A page that asked while this load ran gets its lists now.
     const late = [...this.wanted].filter(k => !want.includes(k));
     if (late.length) setTimeout(() => void this.need(late).catch(() => {}));
    }
    this.recordsLoaded = true;
    this.refreshed++;
    this.loadError = '';
    if (hasFeature('printing') && this.printingFor !== this.company.id) { this.printingFor = this.company.id; quiet(this.loadPrintingDevices()); quiet(this.loadLabels()); }
   } catch (e) { if (turn === this.turn) this.loadError = (e as Error).message; throw e; }
   finally { landed(); }
  } while (this.again);
 }
 // The printing computers load once for the company; after that only when one of them changes (the live update 'printing').
 private printingFor = '';
 async loadPrintingDevices() {
  if (!hasFeature('printing')) { this.printingDevices = printing.devices = []; this.watchOnline(); return; }
  try { const reply = await getPrintingDevices(); this.printingDevices = printing.devices = reply.data ?? []; }
  catch { this.printingDevices = printing.devices = []; }
  this.watchOnline();
 }
 // The layouts made on the company's own APIs, for records' menus; a plan without layouts has none.
 private async loadLabels() { printing.labels = hasFeature('printing') && hasFeature('layouts') ? (await getApiLabels().catch(() => null))?.data ?? [] : []; }
 // A computer shown online is asked about again every 2 minutes while this tab is in front: it can go offline with no
 // announcement (a server restart ends its stream with none), so the Online badge and Instant Print would trust it.
 private onlineCheck: ReturnType<typeof setInterval> | null = null;
 private watchOnline() {
  const any = !!this.user && this.printingDevices.some(d => d.online);
  if (any && !this.onlineCheck) this.onlineCheck = setInterval(() => { if (this.user && document.visibilityState === 'visible') void this.loadPrintingDevices(); }, 120000);
  else if (!any && this.onlineCheck) { clearInterval(this.onlineCheck); this.onlineCheck = null; }
 }
 signedOut() { stopIdle(); this.turn++; this.loading = null; this.bringing = null; this.again = false; this.privacyRequests = []; this.categories = []; this.categoryPrices = {}; printing.labels = []; forgetPlaces(); this.loadedKinds = []; this.wanted = new Set<Kind>(); this.pendingKinds.clear(); clearSessionHint(); if (this.onlineCheck) { clearInterval(this.onlineCheck); this.onlineCheck = null; } this.knownAuth = null; this.recordsLoaded = false; this.cursors = null; this.loadError = ''; this.root = false; this.firms = []; this.unlocking = null; this.events?.close(); this.events = null; this.opened.clear(); this.user = null; this.data = { records:[], team:[] }; this.page = null; this.pageKey = ''; this.pages.clear(); this.early.clear(); this.holds = {}; this.holdTags.clear(); this.statements.clear(); this.hinted.clear(); this.answers.clear(); this.printingFor = ''; this.devices = null; this.printingDevices = printing.devices = []; this.backups = []; this.aes = []; this.aesMatches = []; this.aesJobs = []; this.notices = []; this.archivedNotices = []; this.tickets = []; this.reminders = []; this.planners = []; this.contactTags = []; this.problems = []; this.access = null; setAccess(null); this.setCompany(noCompany()); try { sessionStorage.removeItem(metalKey); } catch { /* no storage */ } }
 // A tab told its session ended asks the browser first. Signing in again in another tab (password or M-Pin) replaces this
 // browser's session and ends the old one, which this tab still held: it carries on in the new session instead of asking to
 // sign in. Only the API's "not signed in" (401) signs it out; a busy or restarting server keeps it as it is. Many calls
 // failing at once ask once. Resolves true when this tab is still signed in.
 private checking: Promise<boolean> | null = null;
 sessionLost(): Promise<boolean> {
  return this.checking ??= (async () => {
   try {
    const auth = await api<AuthResponse>('/auth/me');
    // The other tab signed in to another company: start afresh in it, as a switch does.
    // Another person, or the same one with another role, is a fresh start too: what this tab holds was read as the one before.
    if (auth.company.id !== this.company.id || auth.user.id !== this.user?.id || auth.user.role !== this.user?.role) { location.assign('/'); return true; }
    await this.authenticate(auth);
    return true;
   } catch (e) { return (e as { status?: number }).status !== 401; }
  })().finally(() => { this.checking = null; });
 }
 // A tab showing the sign-in page when the person comes back to it: signed in meanwhile in another tab, it opens too.
 async resume() { if (!this.user && !this.checking) await this.init().catch(() => { /* the sign-in page stays */ }); }
 // Signed out only once the API says so (or says there was no session): a sign-out that did not reach it leaves the session open,
 // and a sign-in page shown over one would tell the person this computer is closed when it is not.
 // Nobody worked here for 15 minutes (idle.ts). The page closes even when the server cannot be told: it ends the session itself.
 // The message waits for whoever comes back, and leaves soon after their first touch or key.
 private async idleOut() { try { await api('/auth/logout', 'POST'); } catch { /* ended already, or no connection */ } if (this.user) this.signedOut(); void import('$lib/toast').then(({ toast }) => { const id = toast.info('You were signed out after 15 minutes without use.', { duration: Infinity }); for (const sign of ['pointerdown', 'keydown'] as const) addEventListener(sign, () => setTimeout(() => toast.dismiss(id), 8000), { once: true, capture: true }); }); }
 async logout() { try { await api('/auth/logout', 'POST'); } catch (e) { if ((e as { status?: number }).status !== 401) throw e; } this.signedOut(); }
 async after<T>(call: Promise<Reply<T>>) { const reply = await call; await this.refresh(); return reply; }
 // Saves and deletes show at once from the API's reply; the rest of the workspace (balances, stock) reloads behind them.
 private async quick<T>(call: Promise<Reply<T>>, show: (data: T) => void) { const reply = await call; show(reply.data); this.refresh().catch(() => { /* the next reload catches up */ }); return reply; }
 // A product saved with a category new to the company adds it to the list (settings.rs): the list reloads.
 // It goes in as a delta does (merged), so racks and bills naming a renamed product, party or rack show the new name at once.
 private put(r: ERPRecord) { this.replaced([r.id]); if (r.kind === 'products' && r.category && !this.categories.includes(r.category)) quiet(this.loadCategories()); this.data.records = merged(this.data.records, [normalize(r)], []); }
 private drop(id: string) { this.replaced([id]); const r = this.data.records.find(x => x.id === id); if (r) r.is_delete = true; }
 create(kind: Kind, input: ERPRecord) { return this.quick<ERPRecord>(api(`/records/${kind}`, 'POST', body(input)), r => this.put(r)); }
 update(input: ERPRecord) { if (input.part) return Promise.reject(new Error('Open the record first, then change it.')); return this.quick<ERPRecord>(api(`/records/${input.kind}/${input.id}`, 'PATCH', body(input)), r => this.put(r)); }
 /** Several works of one employee made one: the oldest stays with all their figures, the others go. */
 mergeWorks(ids: string[], date: string) { return this.quick<ERPRecord>(api('/records/works/merge', 'POST', { ids, date }), r => { this.put(r); for (const id of ids) if (id !== r.id) this.drop(id); }); }
 // One edit for many products or racks, all of them or, if the API refuses one, none.
 bulkEdit(edit: BulkEdit, kind: Kind) { return this.quick<ERPRecord[]>(api(`/records/${kind}`, 'PATCH', edit), rows => rows.forEach(r => this.put(r))); }
 // Several records at once (a run of racks), refreshing once at the end.
 async createMany(kind: Kind, inputs: ERPRecord[]) { try { for (const r of inputs) await api(`/records/${kind}`, 'POST', body(r)); } finally { await this.refresh(); } return { message: `Created ${inputs.length} records`, data: null }; }
 // Several records deleted in turn (ticked racks); the first the API refuses stops the rest and says how far it got. gone hears of each
 // that was deleted.
 async removeMany(records: ERPRecord[], gone: (r: ERPRecord) => void = () => {}) {
  let done = 0;
  try { for (const r of records) { await api(`/records/${r.kind}/${r.id}`, 'DELETE'); this.drop(r.id); gone(r); done++; } }
  catch (e) { throw new Error(`Deleted ${done} of ${records.length}. ${(e as Error).message}`); }
  finally { this.refresh().catch(() => {}); }
  return { message: `Deleted ${done} record${done === 1 ? '' : 's'}`, data: null };
 }
 action(record: ERPRecord, action: 'issue'|'convert'|'stock'|'finish'|'shift'|'status'|'archive', payload?: unknown) {
  const path = `/records/${record.kind}/${record.id}${['issue','convert','stock','finish','shift'].includes(action) ? `/${action}` : ''}`;
  const call = api<Reply>(path, action === 'status' ? 'PATCH' : action === 'archive' ? 'DELETE' : 'POST', payload);
  return action === 'archive' ? this.quick(call, () => this.drop(record.id)) : this.after(call);
 }
 // A bill's payment changes the bill and the party too, so everything reloads before the page shows it.
 pay(input: ERPRecord) { return this.after(api('/records/payments', 'POST', body(input))); }
 // A retail bill (its own table) keeps its payments on itself, with no party to post to; one entered by mistake can be taken back.
 payRetail(bill: ERPRecord, p: Pick<ERPRecord,'date'|'parts'|'cash'|'returnPaise'>) { return this.quick<ERPRecord>(api(`/records/retail/${bill.id}/pay`, 'POST', { date: p.date, parts: p.parts, cash: p.cash ?? [], returnPaise: p.returnPaise ?? 0 }), r => this.put(r)); }
 unpayRetail(bill: ERPRecord, payId: string) { return this.quick<ERPRecord>(api(`/records/retail/${bill.id}/pay/${payId}`, 'DELETE'), r => this.put(r)); }
 // An order's photos and documents (orderfiles.ts makes a photo small before it goes up): each answers with the whole order.
 addOrderFile(id: string, form: FormData) { return this.quick<ERPRecord>(api(`/records/orders/${id}/files`, 'POST', form), r => this.put(r)); }
 removeOrderFile(id: string, file: string) { return this.quick<ERPRecord>(api(`/records/orders/${id}/files/${file}`, 'DELETE'), r => this.put(r)); }
 comment(record: ERPRecord, text: string) { return this.after(api(`/records/${record.kind}/${record.id}/comments`, 'POST', { text })); }
 // Settling closes a party's account, so everything reloads. Settled data loads when its tab opens: settled documents are in no list, only under their settlement.
 settle(party: ERPRecord) { return this.after(api(`/records/${party.kind}/${party.id}/settle`, 'POST')); }
 async loadSettlements(type: Settlement['type'], party = '') { return (await api<Reply<Settlement[]>>(`/settlements?type=${type}&limit=500${party ? `&party=${party}` : ''}`)).data.map(normalizeSettlement); }
 async settled(id: string) { const { data } = await api<Reply<{ settlement: Settlement; party: ERPRecord; docs: ERPRecord[] }>>(`/settlements/${id}`); return { ...data, settlement: normalizeSettlement(data.settlement), party: normalize(data.party), docs: data.docs.map(normalize) }; }
 undoSettlement(s: Settlement) { return this.after(api(`/settlements/${s.id}`, 'DELETE')); }
 search(q: string, kind?: Kind) { return searchRecords(q, kind); }
 // Uploads one photo (product, CAD design or touch sample), signature, logo or picture of a link (its banners and pages); the API stores it under
 // uploads/<company>/<use>/ and returns its ID.
 async addImage(file: File, use: 'products' | 'signatures' | 'logos' | 'cad' | 'links' | 'touch' = 'products') {
  // Photos of products and designs also go up small: lists show that copy (?size=thumb). A die shows its designs' pictures, by their IDs.
  const photo = use !== 'signatures' && use !== 'logos', { full, thumb } = await prepareImage(file, photo, photo ? 'image/webp' : 'image/jpeg');
  const ext = (b: Blob) => b.type === 'image/webp' ? '.webp' : '.jpg';
  const form = new FormData(); form.append('use', use); form.append('file', full, file.name.replace(/\.[^.]*$/, '') + ext(full));
  if (thumb) form.append('thumb', thumb, `thumb${ext(thumb)}`);
  return (await api<Reply<{ id: string }>>('/images', 'POST', form)).data.id;
 }
 // Who signs in to the company: the Team page alone shows them, so they load when it opens.
 async loadTeam() { this.opened.add('team'); const turn = this.turn, team = (await api<Reply<User[]>>('/team?limit=200')).data ?? []; if (turn === this.turn) this.data = { ...this.data, team }; }
 private async thenTeam<T>(call: Promise<Reply<T>>) { const reply = await call; await this.loadTeam(); return reply; }
 addUser(input: { name: string; email: string; username: string; password: string; role: string; uploadMb?: number }) { return this.thenTeam(api('/team', 'POST', input)); }
 // A custom role goes by its ID (u.role is its name and what it opens, written out).
 setUser(u: User, change: { role?: string; active?: boolean; uploadMb?: number }) { return this.thenTeam(api(`/team/${u.id}`, 'PATCH', { role: u.roleId || u.role, active: u.active, ...change })); }
 async updateAccount(username: string) { const reply = await api<Reply<User>>('/account', 'PATCH', { username }); this.user = reply.data; return reply; }
 // Changing the password, one address in two steps: the passwords email a code; the passwords and code change it, which signs out
 // the account's other devices (this one stays).
 passwordCode(current: string, password: string) { return api<Reply>('/account/password', 'POST', { current, password }); }
 changePassword(current: string, password: string, code: string) { return this.withDevices(api<Reply>('/account/password', 'POST', { current, password, code })); }
 // Deleting the account, one address in two steps: the password emails a code; the password and code lock it for 15 days, then it goes.
 deleteCode(password: string) { return api<Reply>('/account/delete', 'POST', { password }); }
 async deleteAccount(password: string, code: string) { const reply = await api<Reply>('/account/delete', 'POST', { password, code }); this.signedOut(); return reply; }
 // Your signed-in devices; once one is main (by an emailed code), only it signs out the others.
 async loadDevices() { this.opened.add('devices'); this.devices = (await api<Reply<Devices>>('/devices')).data; }
 private async withDevices(call: Promise<Reply>) { const reply = await call; if (this.user) quiet(this.loadDevices()); return reply; }
 removeDevice(id: string) { return this.withDevices(api(`/devices/${id}`, 'DELETE')); }
 // One address: no code emails one, the code makes this device the main one.
 mainDeviceCode() { return api<Reply>('/devices/main', 'POST', {}); }
 setMainDevice(code: string) { return this.withDevices(api('/devices/main', 'POST', { code })); }
 // Companies added to this device with one M-Pin (or theirs changed), with the account's password only (pins.rs). The browser's
 // device key goes with it, and a challenge signed with it shows the browser holds it.
 async setPin(companies: string[], mpin: string, password: string) {
  const pair = await deviceKey(true);
  const key = pair ? await publicKey(pair) : '';
  const proof = await prove('save', companies.join(','));
  const reply = await this.withDevices(api<Reply>('/devices/mpin', 'POST', { companies, mpin, password, key, ...proof }));
  quiet(this.loadFirms()); return reply;
 }
 async removePin(id: string) { const reply = await this.withDevices(api<Reply>(`/devices/pins/${id}`, 'DELETE')); quiet(this.loadFirms()); return reply; }
 // The company is one API changed in parts, each named by its key: details, print, settings, templates, processTypes.
 async updateCompany(input: Company) { const reply = await api<Reply<Company>>('/company', 'PATCH', { details: input }); this.setCompany(reply.data); return reply; }
 // logoFit: how the logo sits in its box on printouts (logofit.ts); a new logo starts with none, its whole image.
 async updateLogo(logo: string, logoFit?: LogoFit) { const reply = await api<Reply<Company>>('/company', 'PATCH', { logo, logoFit }); this.setCompany(reply.data); return reply; }
 async updatePrint(input: PrintSettings) { const reply = await api<Reply<Company>>('/company', 'PATCH', { print: input }); this.setCompany(reply.data); return reply; }
 async updatePrintRoutes(input: PrintRoutes) { const reply = await api<Reply<Company>>('/company', 'PATCH', { printRoutes: input }); this.setCompany(reply.data); return reply; }
 // Saving settings opens this tab in the saved metal; rack lines the new rule removed show after the reload.
 // Work templates: names for types of work, kept by the company; whoever enters works can change them.
 // A range group: one saved (a new one has no ID) or deleted a request, so two people editing two groups keep both.
 async saveRangeGroup(rangeGroup: RangeGroup) { const reply = await api<Reply<Company>>('/company', 'PATCH', { rangeGroup }); this.setCompany(reply.data); return reply; }
 async dropRangeGroup(id: string) { const reply = await api<Reply<Company>>('/company', 'PATCH', { dropRangeGroup: id }); this.setCompany(reply.data); return reply; }
 async saveWorkTemplates(templates: WorkTemplate[]) { const reply = await api<Reply<Company>>('/company', 'PATCH', { templates }); this.setCompany(reply.data); return reply; }
 // Process types: the company's catalogue of making steps, saved all at once; whoever changes products can change them.
 async saveProcessTypes(processTypes: ProcessType[]) { const reply = await api<Reply<Company>>('/company', 'PATCH', { processTypes }); this.setCompany(reply.data); return reply; }
 // A product's steps: added at the end (several at once, a customer's job), set pending, in process or done, given to a customer at a
 // price, or removed. Works linked to a step change it on the API. A step's template and price left out come from its process type.
 addProcesses(product: ERPRecord, steps: ProcessStep[], processName = '') { return this.quick<ERPRecord>(api(`/records/products/${product.id}/processes`, 'POST', { processName, steps }), r => this.put(r)); }
 setProcess(product: ERPRecord, id: string, status: ProcessStatus) { return this.changeProcess(product, id, { status }); }
 changeProcess(product: ERPRecord, id: string, change: Partial<Pick<Process,'status'|'customerId'|'processName'|'name'|'ratePaise'|'rateMilli'|'pieceRatePaise'|'pieceRateMilli'|'employeeIds'|'employeeRatePaise'|'employeeRateMilli'|'employeePieceRatePaise'|'employeePieceRateMilli'|'templateId'>>) { return this.quick<ERPRecord>(api(`/records/products/${product.id}/processes/${id}`, 'PATCH', change), r => this.put(r)); }
 removeProcess(product: ERPRecord, id: string) { return this.quick<ERPRecord>(api(`/records/products/${product.id}/processes/${id}`, 'DELETE'), r => this.put(r)); }
 // A job (one customer's steps on a product, customerId as it is: '' for stock) saved at once: steps with an id change, those without are
 // added, the job's others go; no steps deletes the job.
 saveJob(product: ERPRecord, customerId: string, steps: ProcessStep[], processName = '') { return this.quick<ERPRecord>(api(`/records/products/${product.id}/processes`, 'PUT', { processName, customerId, steps }), r => this.put(r)); }
 // A product's cost estimates (marginer versions) are saved apart from the product, all of them at once.
 // A new version has no saved time yet, and a blank one cannot be read as a time.
 // Auto-save sends these often, so the reply (the whole record) replaces it here instead of a reload of every list.
 async saveMarginers(product: ERPRecord, marginers: Marginer[]) { const reply = await api<Reply<ERPRecord>>(`/records/products/${product.id}/marginers`, 'PUT', { marginers: marginers.map(m => ({ ...m, updatedAt: m.updatedAt || undefined })) }); this.put(reply.data); return reply; }
 // An employee's cost estimates, saved apart from the employee like a product's marginer.
 async saveEmployeeCosts(employee: ERPRecord, costs: EmployeeCost[]) { const reply = await api<Reply<ERPRecord>>(`/records/employees/${employee.id}/costs`, 'PUT', { costs: costs.map(e => ({ ...e, updatedAt: e.updatedAt || undefined })) }); this.put(reply.data); return reply; }
 // Fine of a metal's open bills, payments and opening fines to its decimals now (entries made before fine was kept to them).
 async roundOpenFine(metal: Metal) { const reply = await api<Reply<{ changed: number }>>('/company/fine-decimals', 'POST', { metal }); if (reply.data.changed) this.refresh().catch(() => { /* the next reload catches up */ }); return reply; }
 async updateSettings(input: Settings) { const reply = await api<Reply<Company>>('/company', 'PATCH', { settings: input }); try { sessionStorage.removeItem(metalKey); } catch { /* no storage */ } this.setCompany(reply.data); this.refresh().catch(() => { /* the next reload catches up */ }); return reply; }
 // Backups hold the whole database (the root account alone): back it up now, or make a zip of the database or of the uploaded files to
 // download (make), both on POST /backups. Uploading one and restoring take minutes and are apart (backups.svelte.ts).
 async loadBackups() { this.opened.add('backups'); const reply = await api<Reply<Backup[]> & { bucket: string; restoring?: Restoring | null }>('/backups?limit=200'); this.backups = reply.data; this.backupBucket = reply.bucket; return reply.restoring ?? null; }
 async backupNow(make: '' | 'database' | 'files' = '') { const reply = await api<Reply<Backup>>(`/backups${make ? `?make=${make}` : ''}`, 'POST'); await this.loadBackups(); return reply; }
 async deleteBackup(b: Backup) { const reply = await api(`/backups/${b.id}`, 'DELETE'); await this.loadBackups(); return reply; }
 // Annex Ecosystem: invoices other companies on AnnexOne billed to this one, companies holding a customer's GSTIN, and a business to add as a customer.
 async loadAes() { this.opened.add('aes'); const [bills, matches] = await Promise.all([api<Reply<AesInvoice[]> & { processes?: AesJob[] }>('/aes?limit=500'), canWrite(this.user?.role ?? '', 'invoices') ? api<Reply<AesMatch[]>>('/aes/matches?limit=500') : Promise.resolve({ data: [] as AesMatch[] })]); this.aes = bills.data.map(r => ({ ...normalize(r), from: r.from, party: normalize(r.party) })); this.aesJobs = bills.processes ?? []; this.aesMatches = matches.data; }
 async findAes(q: string) { const reply = await api<Reply<ERPRecord>>(`/aes/find?q=${encodeURIComponent(q)}`); return { ...reply, data: normalize({ ...reply.data, kind: 'customers' }) }; }
 // Yes sends the customer's saved invoices to that company; no takes back any that went.
 // A received invoice or payment is in this company's own books (or not yet); until it is, a reminder comes after two days.
 // A record's PDF by email (backend mail.rs): the app draws it as it prints; to is up to five addresses.
 emailRecord(r: ERPRecord, to: string, note: string, pdf: Blob, name: string) { const form = new FormData(); form.set('to', to); form.set('note', note); form.append('file', pdf, name); return sendFile<Reply>(`/records/${r.kind}/${r.id}/email`, form, () => {}); }
 // Accepting what arrived on AES (aes_pages.rs): with a click or a signature image; taking it back takes both businesses.
 // rev is the version the person saw on the page: the API refuses an acceptance of a bill its sender changed since.
 async acceptAes(id: string, rev: string, sign = '') { const reply = await api<Reply>(`/aes/accept/${id}`, 'POST', { sign, rev }); await this.loadAes(); return reply; }
 async unacceptAes(id: string) { const reply = await api<Reply>(`/aes/unaccept/${id}`, 'POST'); await Promise.all([this.loadAes(), this.refresh()]); return reply; }
 async keepAccepted(id: string) { const reply = await api<Reply>(`/aes/unaccept/${id}`, 'DELETE'); await Promise.all([this.loadAes(), this.refresh()]); return reply; }
 // The person's own signature (an uploaded image's ID; blank removes it).
 async saveSignature(image: string) { const reply = await api<Reply<{ signature: string }>>('/auth/signature', 'PUT', { image }); if (this.user) this.user.signature = image || undefined; return reply; }
 async markAesAdded(r: AesInvoice, added: boolean) { const reply = await api<Reply>(`/aes/added/${r.id}`, 'POST', { added }); await this.loadAes(); return reply; }
 async decideAes(m: AesMatch, send: boolean) { const reply = await this.after(api('/aes/matches', 'POST', { customerId: m.customer.id, companyId: m.company.id, send })); await this.loadAes(); return reply; }
 // The inbox's latest 50; the archived ones load when their tab opens.
 async loadNotices() { this.notices = (await api<Reply<Notice[]>>('/notices?limit=50')).data; }
 async loadArchivedNotices() { this.archivedNotices = (await api<Reply<Notice[]>>('/notices?archived=1&limit=100')).data; }
 // ahead shows a small change at once and lets the server follow; one it refuses is put back as the server has it (or as it
 // was, when that cannot be read), and the page says why. Never for money or stock: those show what the server has saved.
 private async ahead<T>(show: () => void, load: () => Promise<unknown>, back: () => void, call: () => Promise<T>): Promise<T> {
  show();
  try { return await call(); } catch (e) { await load().catch(back); throw e; }
 }
 // One notification, or all of them.
 async readNotices(id = '') { const was = this.notices; await this.ahead(() => { this.notices = was.map(n => !id || n.id === id ? { ...n, read: true } : n); }, () => this.loadNotices(), () => { this.notices = was; }, () => api('/notices/read', 'POST', { id })); await this.loadNotices(); }
 // Archive notifications (or move them back to the inbox); with no ids, archive every read one in the inbox.
 async archiveNotices(ids: string[], archived = true) {
  const was = this.notices, wasArchived = this.archivedNotices, moves = (n: Notice) => ids.length ? ids.includes(n.id) : n.read;
  const reply = await this.ahead(() => { if (archived) this.notices = was.filter(n => !moves(n)); else this.archivedNotices = wasArchived.filter(n => !moves(n)); }, () => Promise.all([this.loadNotices(), archived ? null : this.loadArchivedNotices()]), () => { this.notices = was; this.archivedNotices = wasArchived; }, () => api<Reply<{ count: number }>>('/notices/archive', 'POST', ids.length ? { ids, archived } : { read: true, archived: true }));
  await Promise.all([this.loadNotices(), archived && !this.archivedNotices.length ? Promise.resolve() : this.loadArchivedNotices()]); return reply; }
 async loadTickets() { this.opened.add('tickets'); this.tickets = (await api<Reply<Ticket[]>>('/care?limit=500')).data; }
 // A report's status ({ status }) and an answer ({ text }) go to one address.
 async replyTicket(id: string, text: string) { const reply = await api(`/care/${id}`, 'PATCH', { text }); await this.loadTickets(); return reply; }
 async setTicket(id: string, status: Ticket['status']) { const reply = await api(`/care/${id}`, 'PATCH', { status }); await this.loadTickets(); return reply; }
 async loadReminders() { this.opened.add('reminders'); this.reminders = (await api<Reply<Reminder[]>>('/reminders?limit=1000')).data; }
 private async withReminders<T>(call: Promise<Reply<T>>) { const reply = await call; await this.loadReminders(); return reply; }
 saveReminder(input: ReminderInput, id = '') { return this.withReminders(api<Reply<Reminder>>(`/reminders${id ? `/${id}` : ''}`, id ? 'PATCH' : 'POST', input)); }
 deleteReminder(r: Reminder) { const was = this.reminders; return this.withReminders(this.ahead(() => { this.reminders = was.filter(x => x.id !== r.id); }, () => this.loadReminders(), () => { this.reminders = was; }, () => api<Reply>(`/reminders/${r.id}`, 'DELETE'))); }
 // Paid moves a repeating reminder to its next date and closes a one-time one, and files the payment under Expenses (in
 // the metal's book the app is in) unless expense is false; undo takes the last payment back, with its expense.
 payReminder(r: Reminder, paid: { date: string; amountPaise: number; note: string; expense: boolean; method: string }) { return this.withReminders(api<Reply<Reminder>>(`/reminders/${r.id}/paid`, 'POST', { ...paid, metal: this.metal })); }
 undoReminder(r: Reminder) { return this.withReminders(api<Reply<Reminder>>(`/reminders/${r.id}/paid`, 'POST', { undo: true })); }
 // Email now: to the reminder's own addresses, else Settings → Notifications, whether or not it emails by itself.
 emailReminder(r: Reminder) { return this.withReminders(api<Reply>(`/reminders/${r.id}/email`, 'POST')); }
 // Planner: saving a planner writes its milestones' reminders too, so both reload.
 async loadPlanners() { this.opened.add('planners'); this.planners = (await api<Reply<Planner[]>>('/planner')).data ?? []; }
 private async withPlanners<T>(call: Promise<Reply<T>>) { const reply = await call; await this.loadPlanners(); if (this.opened.has('reminders')) quiet(this.loadReminders()); return reply; }
 savePlanner(input: PlannerInput, id = '') { return this.withPlanners(api<Reply<Planner>>(`/planner${id ? `/${id}` : ''}`, id ? 'PATCH' : 'POST', input)); }
 deletePlanner(p: Planner) { return this.plannersAhead(list => list.filter(x => x.id !== p.id), () => api<Reply>(`/planner/${p.id}`, 'DELETE')); }
 tickMilestone(p: Planner, milestoneId: string, done: boolean) { return this.plannersAhead(list => list.map(x => x.id === p.id ? { ...x, milestones: x.milestones.map(m => m.id === milestoneId ? { ...m, done } : m) } : x), () => api<Reply<Planner>>(`/planner/${p.id}/milestones/${milestoneId}`, 'POST', { done })); }
 private plannersAhead<T>(change: (list: Planner[]) => Planner[], call: () => Promise<Reply<T>>) { const was = this.planners; return this.withPlanners(this.ahead(() => { this.planners = change(was); }, () => this.loadPlanners(), () => { this.planners = was; }, call)); }
 // Contacts (contact_list.rs): the page reads its people from the server by itself, 15 at a time, and again each time changes.contacts
 // moves, which every change here moves too. Only the company's tags are kept here, each with how many people have it.
 async loadContactTags() { this.opened.add('contacts'); this.contactTags = (await api<Reply<{ tags: ContactTag[] }>>('/contacts/tags')).data.tags ?? []; }
 private async contactsChange<T>(call: Promise<Reply<T>>) { const reply = await call; this.changes.contacts = (this.changes.contacts ?? 0) + 1; return reply; }
 async saveContactTag(name: string, id = '') { const reply = await this.contactsChange(api<Reply<ContactTag>>(`/contacts/tags${id ? `/${id}` : ''}`, id ? 'PATCH' : 'POST', { name })); await this.loadContactTags(); return reply; }
 async deleteContactTag(t: ContactTag) { const reply = await this.contactsChange(api<Reply>(`/contacts/tags/${t.id}`, 'DELETE')); await this.loadContactTags(); return reply; }
 // tagContact puts these tags on a person in place of those they had.
 async tagContact(who: string, tagIds: string[]) { const reply = await this.contactsChange(api<Reply<TaggedContact>>('/contacts/tagged', 'PUT', { who, tagIds })); quiet(this.loadContactTags()); return reply; }
 saveContact(input: ContactInput, id = '') { return this.contactsChange(api<Reply<Contact>>(`/contacts${id ? `/${id}` : ''}`, id ? 'PATCH' : 'POST', input)); }
 // importContacts takes in the people of a .vcf file (vcf.ts); check only counts them. A customer can get a new number by it, so
 // the records are asked for again too.
 async importContacts(contacts: ContactInput[], check: boolean) { const call = api<Reply<ContactImport>>('/contacts/import', 'POST', { contacts, check }); if (check) return call; const reply = await this.contactsChange(call); quiet(this.refresh()); return reply; }
 // tidyContacts writes every number one way and makes one of the contacts that share a number; check only counts them.
 async tidyContacts(check: boolean) { const call = api<Reply<ContactTidy>>('/contacts/tidy', 'POST', { check }); if (check) return call; const reply = await this.contactsChange(call); quiet(this.loadContactTags()); return reply; }
 async deleteContact(id: string) { const reply = await this.contactsChange(api<Reply>(`/contacts/${id}`, 'DELETE')); quiet(this.loadContactTags()); return reply; }
 // Problem reports to AnnexOne (care.rs): the Report a problem button on Customer care, and their answers.
 async loadProblems() { this.opened.add('problems'); this.problems = (await api<Reply<Problem[]>>('/problems?limit=200')).data; }
 async reportProblem(input: { topic: string; text: string; page?: string; version?: string }) { const reply = await api<Reply<Problem>>('/problems', 'POST', input); quiet(this.loadProblems()); return reply; }
 async addToProblem(id: string, text: string) { const reply = await api<Reply<Problem>>(`/problems/${id}`, 'POST', { text }); await this.loadProblems(); return reply; }
 async safetyReport() { return (await api<Reply<SafetyReport>>('/care/safety')).data; }
}
