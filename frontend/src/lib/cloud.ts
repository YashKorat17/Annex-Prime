import { api, sendPart, type Reply } from './api';
// AnnexOne Cloud (the API's cloud.go): the company's own website on this server. AnnexOne Desktop uploads the project (or this page
// a .zip of it), the server checks it, Build builds it, and once built it goes live at <slug>.<domain> by itself. An account has one
// site; the root account any number. Limits are root's, per site (root console → Cloud).

export interface CloudLimits { diskMb: number; memoryMb: number; cpuMilli: number; bandwidthGb: number; uploadMb: number; buildMinutes: number; requestsPerMinute: number; egress: boolean }
// The check of the newest upload: what the project is, how it installs, builds and starts, and what stops it (errors) or may (warnings).
export interface CloudCheck { framework: string; label: string; mode: 'static' | 'node' | ''; install: string; build: string; start: string; output: string; node: string; manager: string; files: number; bytes: number; skipped: number; warnings: string[] | null; errors: string[] | null; at: string }
export type CloudState = 'new' | 'checked' | 'check_failed' | 'building' | 'build_failed' | 'running' | 'stopped' | 'crashed';
// What the runner says of the site now: its last build and its server.
export interface CloudRun { build: { ver: number; state: string; startedAt: string; endedAt: string; exit: number; error: string }; mode: string; ver: number; running: boolean; state: string; restarts: number; exit: number; oom: boolean; since: string; disk: number; note: string }
export interface CloudSite { id: string; name: string; slug: string; state: CloudState; message: string; version: number; buildVersion: number; liveVersion: number; check: CloudCheck | null; limits: CloudLimits; env: string[] | null; usage: { month: string; bytes: number; requests: number; diskBytes: number }; createdAt: string; updatedAt: string; builtAt?: string; liveAt?: string; url: string; company?: string; run?: CloudRun }
export interface CloudList { sites: CloudSite[] | null; left: number; max: number; domain: string; on: boolean; limits: CloudLimits; partBytes: number }

export const stateLabels: Record<CloudState, string> = { new: 'Waiting for its first upload', checked: 'Checked, ready to build', check_failed: 'Check found a problem', building: 'Building', build_failed: 'Build failed', running: 'Live', stopped: 'Stopped', crashed: 'Restarting after a crash' };
// The tone of a state: live is green, a problem red, work in hand amber, the rest grey.
export const stateTone = (s: CloudState) => s === 'running' ? 'ok' : s === 'check_failed' || s === 'build_failed' || s === 'crashed' ? 'bad' : s === 'building' || s === 'checked' ? 'busy' : 'idle';

export const bytes = (n: number) => n >= 1 << 30 ? `${(n / (1 << 30)).toFixed(n >= 10 * (1 << 30) ? 0 : 1)} GB` : n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(n >= 10 * (1 << 20) ? 0 : 1)} MB` : n >= 1024 ? `${Math.round(n / 1024)} KB` : `${n} B`;
export const cores = (milli: number) => milli >= 1000 ? `${+(milli / 1000).toFixed(2)} core${milli === 1000 ? '' : 's'}` : `${milli / 10}% of a core`;

// The four steps a version goes through, and where the site is on them: done, now, failed or still to come.
export type StepState = 'done' | 'now' | 'failed' | 'todo';
export function steps(s: CloudSite | null): { key: string; label: string; state: StepState; note: string }[] {
 const st = s?.state ?? 'new';
 const up: StepState = s && s.version > 0 ? 'done' : 'now';
 const check: StepState = !s || !s.version ? 'todo' : st === 'check_failed' || (s.check?.errors?.length ?? 0) > 0 ? 'failed' : 'done';
 const build: StepState = check !== 'done' ? 'todo' : st === 'building' ? 'now' : st === 'build_failed' ? 'failed' : s!.liveVersion >= s!.version || st === 'running' && s!.buildVersion === s!.version ? 'done' : 'now';
 const live: StepState = build !== 'done' ? 'todo' : st === 'running' ? 'done' : st === 'crashed' ? 'failed' : 'now';
 return [
  { key: 'upload', label: 'Upload', state: up, note: s?.version ? `Version ${s.version}` : 'From AnnexOne Desktop' },
  { key: 'check', label: 'Check', state: check, note: s?.check ? s.check.label || 'Not runnable' : 'Framework, commands' },
  { key: 'build', label: 'Build', state: build, note: st === 'building' ? 'In progress' : st === 'build_failed' ? 'See the build log' : s?.buildVersion ? `Version ${s.buildVersion}` : 'Install and build' },
  { key: 'live', label: 'Live', state: live, note: st === 'running' ? `Version ${s?.liveVersion}` : st === 'stopped' ? 'Stopped' : 'On its address' },
 ];
}

export const loadCloud = () => api<Reply<CloudList>>('/cloud').then(r => r.data);
export const loadSite = (id: string) => api<Reply<CloudSite>>(`/cloud/sites/${id}`).then(r => r.data);

// uploadZip sends a project's .zip in parts (partBytes each) with its progress, 0 to 1; the last part's reply holds the check, read
// with loadSite after.
export async function uploadZip(site: string, file: Blob, partBytes: number, progress: (done: number) => void) {
 const upload = Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('');
 const parts = Math.max(1, Math.ceil(file.size / partBytes));
 for (let i = 0; i < parts; i++) {
  const part = file.slice(i * partBytes, Math.min(file.size, (i + 1) * partBytes));
  const sent = await sendPart(`/cloud/sites/${site}/upload?upload=${upload}&part=${i}&parts=${parts}`, part, loaded => progress((i * partBytes + loaded) / file.size));
  // sendPart takes a 409 as "go on from here" (posts' uploads); here it means a build is running.
  if (sent.status === 409) throw new Error('A build is running; upload when it has finished');
 }
 progress(1);
 return loadSite(site);
}
