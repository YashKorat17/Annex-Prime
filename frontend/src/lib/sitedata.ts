import { api, sendFile, type Reply } from './api';
import type { Feature } from './types';
// What the public site shows from the API (site.go): the plans root left on in the root console, and the installers on this
// server. Both are open to anyone.

// A plan as the Plans page shows it. days: how long one subscription runs (0: no end); maxUsers: team members besides the owner
// (0: any); maxCompanies: companies on the account (0: up to the server's limit); default: new accounts start on it.
export interface SitePlan { id: string; name: string; about: string; pricePaise: number; days: number; features: string[]; maxUsers: number; maxCompanies: number; default: boolean }
// open: no plan is the default, so a new account has every feature until root gives it a plan.
export interface SitePlans { plans: SitePlan[]; features: Feature[]; maxCompanies: number; open: boolean }
export const sitePlans = async () => (await api<Reply<SitePlans>>('/public/plans')).data;

// One installer: AnnexOne Printing's .msi, newest version first.
export interface SiteDownload { file: string; app: string; version: string; kind: 'msi' | 'exe'; size: number; sha256: string; updatedAt: string; url: string }
export const siteDownloads = async () => (await api<Reply<SiteDownload[]>>('/public/downloads')).data;

// Putting an installer up or taking one down goes through the root console (/api/root/downloads): only on root's main device,
// with the root console's password confirmed lately (a 428 asks for it; see root.ts rootLocked).
export async function uploadDownload(file: File, version?: string, progress?: (percent: number) => void): Promise<SiteDownload> {
 const form = new FormData();
 form.append('file', file);
 if (version?.trim()) form.append('version', version.trim());
 if (progress) {
  const reply = await sendFile<Reply<SiteDownload>>('/root/downloads', form, progress);
  return reply.data;
 }
 return (await api<Reply<SiteDownload>>('/root/downloads', 'POST', form)).data;
}

export async function deleteDownload(file: string): Promise<void> {
 await api<Reply<{ file: string }>>(`/root/downloads/${encodeURIComponent(file)}`, 'DELETE');
}

// "₹1,499" or "Free".
export const planPrice = (p: Pick<SitePlan, 'pricePaise'>) => p.pricePaise > 0 ? new Intl.NumberFormat('en-IN', { style: 'currency', currency: 'INR', maximumFractionDigits: p.pricePaise % 100 ? 2 : 0 }).format(p.pricePaise / 100) : 'Free';
// How long one payment lasts: "a month", "a year", "90 days", or no end.
export function planTerm(days: number) {
 if (!days) return 'no end date';
 if (days === 30 || days === 31) return 'a month';
 if (days === 365 || days === 366) return 'a year';
 if (days % 365 === 0) return `${days / 365} years`;
 if (days === 7) return 'a week';
 return `${days} days`;
}
// The features every plan has, whatever root chose (plans.go: they are never checked).
export const everyPlan = ['Customers and their ledgers', 'Products and stock by touch', 'Metal stock', 'Settlements', 'Statistics', 'Settings and devices', 'Search'];
export const megabytes = (bytes: number) => `${(bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)} MB`;
