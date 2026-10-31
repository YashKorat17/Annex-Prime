import { api, sendFile, setAuth, loadWorkspace, searchRecords, shrinkImage, type AuthResponse, type Reply } from './api';
import { inMetal, normalize, settingsOf, setWeightDecimals, type BulkEdit, type ERPRecord, type Kind, type Metal, type Workspace, type User, type Company, type FileMeta, type Backup, type PrintSettings, type Settings } from './types';
// The API sets timestamps itself; a blank form's empty createdAt cannot be decoded as a time.
const body = (r: ERPRecord) => ({ ...r, createdAt: undefined, updatedAt: undefined });
const noCompany = (): Company => ({ id:'', name:'', slug:'', currency:'INR' });
// The header switch's choice lasts for this tab; a new tab opens in the company's metal (Settings).
const metalKey = 'annexprime-metal';
const savedMetal = (): Metal | null => { try { const m = sessionStorage.getItem(metalKey); return m === 'Gold' || m === 'Silver' ? m : null; } catch { return null; } };
// Everything comes from the API; each change refreshes the workspace and returns the API's message.
// Saves and deletes show their record at once and reload the rest in the background.
export class WorkspaceStore {
 data = $state<Workspace>({ records:[], team:[], audit:[] });
 records = $derived(this.data.records.filter(r=>!r.is_delete));
 // The metal the app works in: the company's (Settings), or the header switch's choice for this tab; lists show only its records.
 metal = $state<Metal>(savedMetal() ?? 'Gold');
 view = $derived(this.records.filter(r=>inMetal(r, this.metal)));
 setMetal(metal: Metal) { if (this.settings.oneMetal) return; this.metal = metal; try { sessionStorage.setItem(metalKey, metal); } catch { /* no storage */ } }
 // Every company the API returns passes here, so its weight decimals and metal apply at once.
 private setCompany(c: Company) { this.company = c; const s = settingsOf(c); setWeightDecimals(s.weightDecimals); if (s.oneMetal || !savedMetal()) this.metal = s.metal; }
 files = $state<FileMeta[]>([]);
 backups = $state<Backup[]>([]);
 user = $state<User | null>(null);
 company = $state<Company>(noCompany());
 settings = $derived(settingsOf(this.company));
 async init() { try { await this.authenticate(await api<AuthResponse>('/auth/me')); } catch { this.user = null; } }
 async authenticate(auth: AuthResponse) { setAuth(auth); this.user = auth.user; this.setCompany(auth.company); await this.refresh(); }
 // A slower, older reload never overwrites a newer one.
 private loads = 0;
 private loadedAt = 0;
 // Another tab, phone or person may have changed records (deleted a customer, issued a bill), so the
 // app reloads when it comes back into view and when a form opens, at most every 5 seconds.
 // ponytail: reloads every record; send only changes (SSE from Redis) once lists grow large.
 sync() { if (Date.now() - this.loadedAt > 5000) this.refresh().catch(() => { /* the next reload catches up */ }); }
 async refresh() { if (!this.user) return; this.loadedAt = Date.now(); const n = ++this.loads; const { company, ...data } = await loadWorkspace(this.user.role); if (n !== this.loads) return; this.data = data; this.setCompany(company); }
 signedOut() { this.user = null; this.data = { records:[], team:[], audit:[] }; this.files = []; this.backups = []; this.setCompany(noCompany()); try { sessionStorage.removeItem(metalKey); } catch { /* no storage */ } }
 async logout() { try { await api('/auth/logout', 'POST'); } finally { this.signedOut(); } }
 async after<T>(call: Promise<Reply<T>>) { const reply = await call; await this.refresh(); return reply; }
 // Saves and deletes show at once from the API's reply; the rest of the workspace (balances, stock) reloads behind them.
 private async quick<T>(call: Promise<Reply<T>>, show: (data: T) => void) { const reply = await call; show(reply.data); this.refresh().catch(() => { /* the next reload catches up */ }); return reply; }
 private put(r: ERPRecord) { const row = normalize(r); const i = this.data.records.findIndex(x => x.id === row.id); if (i < 0) this.data.records.unshift(row); else this.data.records[i] = row; }
 private drop(id: string) { const r = this.data.records.find(x => x.id === id); if (r) r.is_delete = true; }
 create(kind: Kind, input: ERPRecord) { return this.quick<ERPRecord>(api(`/records/${kind}`, 'POST', body(input)), r => this.put(r)); }
 update(input: ERPRecord) { return this.quick<ERPRecord>(api(`/records/${input.kind}/${input.id}`, 'PATCH', body(input)), r => this.put(r)); }
 // One edit for many products or racks, all of them or, if the API refuses one, none.
 bulkEdit(edit: BulkEdit, kind: Kind) { return this.quick<ERPRecord[]>(api(`/records/${kind}`, 'PATCH', edit), rows => rows.forEach(r => this.put(r))); }
 // Several records at once (a run of racks), refreshing once at the end.
 async createMany(kind: Kind, inputs: ERPRecord[]) { try { for (const r of inputs) await api(`/records/${kind}`, 'POST', body(r)); } finally { await this.refresh(); } return { message: `Created ${inputs.length} records`, data: null }; }
 // Several records deleted in turn (ticked racks); the first the API refuses stops the rest and says how far it got.
 async removeMany(records: ERPRecord[]) {
  let done = 0;
  try { for (const r of records) { await api(`/records/${r.kind}/${r.id}`, 'DELETE'); this.drop(r.id); done++; } }
  catch (e) { throw new Error(`Deleted ${done} of ${records.length}. ${(e as Error).message}`); }
  finally { this.refresh().catch(() => {}); }
  return { message: `Deleted ${done} record${done === 1 ? '' : 's'}`, data: null };
 }
 action(record: ERPRecord, action: 'issue'|'convert'|'stock'|'shift'|'status'|'archive', payload?: unknown) {
  const path = `/records/${record.kind}/${record.id}${['issue','convert','stock','shift'].includes(action) ? `/${action}` : ''}`;
  const call = api<Reply>(path, action === 'status' ? 'PATCH' : action === 'archive' ? 'DELETE' : 'POST', payload);
  return action === 'archive' ? this.quick(call, () => this.drop(record.id)) : this.after(call);
 }
 // A bill's payment changes the bill and the party too, so everything reloads before the page shows it.
 pay(input: ERPRecord) { return this.after(api('/records/payments', 'POST', body(input))); }
 comment(record: ERPRecord, text: string) { return this.after(api(`/records/${record.kind}/${record.id}/comments`, 'POST', { text })); }
 search(q: string, kind?: Kind) { return searchRecords(q, kind); }
 // Uploads one photo (product) or signature; the API stores it under uploads/<company>/<use>/ and returns its ID.
 async addImage(file: File, use: 'products' | 'signatures' = 'products') {
  const form = new FormData(); form.append('use', use); form.append('file', await shrinkImage(file), file.name.replace(/\.[^.]*$/, '') + '.jpg');
  return (await api<Reply<{ id: string }>>('/images', 'POST', form)).data.id;
 }
 addUser(input: { name: string; email: string; password: string; role: string }) { return this.after(api('/team', 'POST', input)); }
 toggleUser(u: User) { return this.after(api(`/team/${u.id}`, 'PATCH', { role: u.role, active: !u.active })); }
 async updateAccount(username: string) { const reply = await api<Reply<User>>('/account', 'PATCH', { username }); this.user = reply.data; return reply; }
 async updateCompany(input: Company) { const reply = await api<Reply<Company>>('/company', 'PATCH', input); this.setCompany(reply.data); return reply; }
 async updatePrint(input: PrintSettings) { const reply = await api<Reply<Company>>('/company/print', 'PATCH', input); this.setCompany(reply.data); return reply; }
 // Saving settings opens this tab in the saved metal; rack lines the new rule removed show after the reload.
 async updateSettings(input: Settings) { const reply = await api<Reply<Company>>('/company/settings', 'PATCH', input); try { sessionStorage.removeItem(metalKey); } catch { /* no storage */ } this.setCompany(reply.data); this.refresh().catch(() => { /* the next reload catches up */ }); return reply; }
 async loadFiles() { this.files = (await api<Reply<FileMeta[]>>('/files')).data; }
 async uploadFile(file: File, progress: (percent: number) => void) { const form = new FormData(); form.append('file', file); const reply = await sendFile('/files', form, progress); await this.loadFiles(); return reply; }
 async deleteFile(f: FileMeta) { const reply = await api(`/files/${f.id}`, 'DELETE'); await this.loadFiles(); return reply; }
 async loadBackups() { this.backups = (await api<Reply<Backup[]>>('/backups')).data; }
 async backupNow() { const reply = await api('/backups', 'POST'); await this.loadBackups(); return reply; }
 async uploadBackup(file: File) { const form = new FormData(); form.append('file', file); const reply = await api('/backups/upload', 'POST', form); await this.loadBackups(); return reply; }
 async restoreBackup(b: Backup) { const reply = await api(`/backups/${b.id}/restore`, 'POST', { confirm: 'RESTORE' }); await Promise.all([this.refresh(), this.loadBackups(), this.loadFiles()]); return reply; }
 async deleteBackup(b: Backup) { const reply = await api(`/backups/${b.id}`, 'DELETE'); await this.loadBackups(); return reply; }
}
