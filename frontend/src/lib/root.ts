import { api, type MCXExpiryItem, type Reply } from './api';
import type { Audit, Block, Company, Feature, Plan, Problem, RootAccount, RootOverview, Subscription } from './types';
// The root console's calls (root.rs). The API decides who opens it, never this page: only the root account, in the company it
// registered, signed in on the master console, with its password confirmed on this session lately. A 428 asks for the password again.
export const rootLocked = (e: unknown) => (e as { status?: number }).status === 428;
export interface RootLock { unlocked: boolean; until?: string }
export const rootState = async () => (await api<Reply<RootLock>>('/root/unlock')).data;
export const unlockRoot = async (password: string) => (await api<Reply<RootLock>>('/root/unlock', 'POST', { password })).data;
export const lockRoot = () => api<Reply<RootLock>>('/root/unlock', 'DELETE');
export const rootOverview = async () => (await api<Reply<RootOverview>>('/root/overview')).data;
// Every account, newest first: q finds an owner, a company (name, company ID, GSTIN) or a team member.
export const rootAccounts = (q: string, filter: string, limit: number, offset: number) => api<Reply<RootAccount[]>>(`/root/accounts?q=${encodeURIComponent(q)}&filter=${filter}&limit=${limit}&offset=${offset}`);
// endsAt: the last day (YYYY-MM-DD) or blank for no end; full: every feature without a plan.
export interface GiveInput { planId?: string; full: boolean; free: boolean; endsAt: string; note: string }
export const giveSubscription = (id: string, input: GiveInput) => api<Reply<Subscription>>(`/root/accounts/${id}/subscription`, 'PUT', input);
export const endSubscription = (id: string) => api<Reply>(`/root/accounts/${id}/subscription`, 'DELETE');
/** Every model of AI insights for one person (owner or team member), or Statistics, Demand and Customers only. */
export const setAiAccess = (personId: string, on: boolean) => api<Reply>(`/root/people/${personId}/ai`, 'POST', { on });
/** Live rates access (MCX and live bullion feeds) for one person (owner or team member). Root always has it. */
export const setLiveRateAccess = (personId: string, on: boolean) => api<Reply>(`/root/people/${personId}/live-rate`, 'POST', { on });
export const setStorageLimit = (id: string, storageMb: number) => api<Reply<{ storageMb: number }>>(`/root/accounts/${id}/storage`, 'PATCH', { storageMb });
// The files a company keeps in Storage (root.rs, root_files): names and sizes alone. Deleting them is for good, and the company reads why.
export interface RootFile { id: string; name: string; folder: string; size: number; by: string; createdAt: string; private: boolean }
export const rootFiles = (tid: string, q: string, sort: 'size' | 'new', page: number, limit: number) => api<Reply<RootFile[]> & { usedBytes: number }>(`/root/companies/${tid}/files?q=${encodeURIComponent(q)}&sort=${sort}&page=${page}&limit=${limit}`);
export const rootDeleteFiles = (tid: string, ids: string[], why: string) => api<Reply<{ files: number; bytes: number }>>(`/root/companies/${tid}/files/delete`, 'POST', { ids, why });
export const suspendAccount = (id: string, suspend: boolean, reason = '') => api<Reply>(`/root/accounts/${id}/suspend`, 'POST', { suspend, reason });
export interface PlanList { plans: Plan[]; accounts: Record<string, number>; features: Feature[]; maxCompanies: number }
export const rootPlans = async () => (await api<Reply<PlanList>>('/root/plans')).data;
// The public site's switches (site.rs): plansPage shows the Plans page and its links to everyone.
export const siteFlags = async () => (await api<Reply<{ plansPage: boolean }>>('/public/site')).data;
export const saveSiteFlags = (flags: { plansPage: boolean }) => api<Reply<{ plansPage: boolean }>>('/root/site', 'PUT', flags);
export type PlanInput = Pick<Plan, 'name' | 'about' | 'pricePaise' | 'days' | 'features' | 'maxUsers' | 'maxCompanies' | 'storageMb' | 'default' | 'active'>;
export const savePlan = (id: string, p: PlanInput) => id ? api<Reply<Plan>>(`/root/plans/${id}`, 'PATCH', p) : api<Reply<Plan>>('/root/plans', 'POST', p);
export const deletePlan = (id: string) => api<Reply>(`/root/plans/${id}`, 'DELETE');
// status: '' every report, waiting (not resolved), open, working or resolved.
export const rootProblems = async (status: string, q: string) => (await api<Reply<Problem[]>>(`/root/problems?status=${status}&q=${encodeURIComponent(q)}`)).data;
export const answerProblem = (id: string, text: string) => api<Reply<Problem>>(`/root/problems/${id}`, 'PATCH', { text });
export const setProblemStatus = (id: string, status: Problem['status']) => api<Reply<Problem>>(`/root/problems/${id}`, 'PATCH', { status });
export interface BlockList { blocks: Block[]; deviceStrikes: number; clientStrikes: number; deviceHours: number; clientHours: number }
export const rootBlocks = async () => (await api<Reply<BlockList>>('/root/blocks')).data;
export const liftBlock = (id: string) => api<Reply>(`/root/blocks/${id}`, 'DELETE');
export const keepBlock = (id: string) => api<Reply>(`/root/blocks/${id}`, 'PATCH', { forGood: true });
// A block still running: not lifted, and no end or an end ahead.
export const blockRunning = (b: Block) => !b.liftedAt && (!b.until || new Date(b.until).getTime() > Date.now());
// Usage (root.rs): how each person and company used AnnexOne in the last days (1–366), and the activity logs kept on disk, a file a day.
export interface UsageUser { id: string; name: string; email: string; username: string; role: string; root?: boolean; active: boolean; company: string; createdAt: string; devices: number; lastSeen?: string; actions: number; signIns: number; activeDays: number; lastAction?: string; lastAt?: string; lastIp?: string }
export interface UsageCompany { id: string; name: string; owner: string; users: number; records: number; storage: number; actions: number; lastAt?: string }
export interface Usage { days: number; since: string; users: UsageUser[]; companies: UsageCompany[] }
export const rootUsage = async (days: number) => (await api<Reply<Usage>>(`/root/usage?days=${days}`)).data;
export interface LogFile { day: string; size: number; updated: string }
// Every company's activity log in one list, newest first (the master console's Usage → Activity); each entry names its company.
export const rootActivity = (q: string, page: number, limit: number) => api<Reply<(Audit & { company?: string })[]> & { total: number }>(`/root/activity?q=${encodeURIComponent(q)}&page=${page}&limit=${limit}`);
export const rootLogs = async () => (await api<Reply<{ files: LogFile[]; size: number }>>('/root/logs')).data;
// All data: one company's own records of each kind and its activity log, read only (backend root.rs).
export interface RootCompanyData { company: Company; counts: Record<string, number> }
export const rootCompanyData = async (tid: string) => (await api<Reply<RootCompanyData>>(`/root/companies/${encodeURIComponent(tid)}/data`)).data;
export const rootCompanyRows = <T = Record<string, unknown>>(tid: string, kind: string, q: string, page: number, limit: number) =>
 api<Omit<Reply<T[]>, 'total'> & { total: number; page: number; limit: number }>(`/root/companies/${encodeURIComponent(tid)}/data/${encodeURIComponent(kind)}?q=${encodeURIComponent(q)}&page=${page}&limit=${limit}`);
// MCX expiry dates for every company (backend mcx.rs): each metal's active ones (fetched or root's own, the default marked), the
// ones root removed, and each contract's last kept quote (rupees a kilogram). minimum: how many each metal keeps at least.
export interface McxKept { lastPrice: string; change: string; perChange: string; updated: string; at: string }
export interface McxMetal { commodity: 'GOLD' | 'SILVER'; expiries: MCXExpiryItem[]; removed: string[]; default: string; shown: string; fetchedAt?: string; changedAt?: string; quotes: Record<string, McxKept>; kept: number }
export interface McxState { gold: McxMetal; silver: McxMetal; minimum: number }
export const rootMcx = async () => (await api<Reply<McxState>>('/root/mcx')).data;
export const refreshMcx = () => api<Reply<McxState>>('/root/mcx/refresh', 'POST');
export const addMcxExpiry = (commodity: string, date: string) => api<Reply<McxState>>('/root/mcx/expiries', 'POST', { commodity, date });
export const removeMcxExpiry = (commodity: string, date: string) => api<Reply<McxState>>(`/root/mcx/expiries/${commodity}/${date}`, 'DELETE');
// A blank date follows the nearest contract.
export const setMcxDefault = (commodity: string, date: string) => api<Reply<McxState>>('/root/mcx/default', 'PUT', { commodity, date });
// The AnnexMart verified badge of a company (backend follows.rs).
// Frees a GSTIN another business typed as its own, for its real holder to enter.
export const releaseGstin = (tid: string) => api<Reply>(`/root/companies/${tid}/gstin`, 'DELETE');
export const setVerified = (tid: string, verified: boolean) => api<Reply<{ verified: boolean }>>(`/root/companies/${tid}/verified`, 'PUT', { verified });
