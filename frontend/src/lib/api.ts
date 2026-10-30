import type { Company, ERPRecord, User, Workspace } from './types';
import { kinds, normalize } from './types';
let csrf = '';
let signedOut = () => {};
export interface AuthResponse { user: User; company: Company; csrfToken: string; message?: string }
// Every API reply carries a message for the person; data holds the record or rows.
export interface Reply<T = unknown> { message: string; data: T; total?: number }
// A 401 from anything but the sign-in calls means the session ended: back to the sign-in page.
export const onSignedOut = (fn: () => void) => { signedOut = fn; };
export async function api<T = Reply>(path: string, method = 'GET', body?: unknown): Promise<T> {
 const form = body instanceof FormData;
 const response = await fetch(`/api${path}`, { method, credentials:'same-origin', headers: { ...(body !== undefined && !form ? {'Content-Type':'application/json'} : {}), ...(method !== 'GET' ? {'X-CSRF-Token':csrf} : {}) }, body: form ? body : body !== undefined ? JSON.stringify(body) : undefined });
 const data = await response.json().catch(() => ({}));
 if (!response.ok) {
  if (response.status === 401 && !path.startsWith('/auth/')) signedOut();
  throw new Error(data.error || (response.status >= 500 || response.status === 0 ? 'The server is unavailable. Start the API and database services, then try again.' : 'Request failed'));
 }
 return data as T;
}
export function setAuth(auth: AuthResponse) { csrf = auth.csrfToken; }
export async function loadWorkspace(role: string): Promise<Workspace & { company: Company }> {
 const lists = await Promise.all(kinds.map(async kind => { let page = 1; const rows = []; while (true) { const result = await api<Reply<ERPRecord[]>>(`/records/${kind}?limit=200&page=${page}`); rows.push(...result.data); if(rows.length>=(result.total??0) || !result.data.length) break; page++; } return rows; }));
 const admin = ['owner','admin'].includes(role);
 const [team, audit, me] = await Promise.all([admin ? api<Reply<User[]>>('/team') : Promise.resolve({data:[]}), admin ? api<Reply<Workspace['audit']>>('/audit') : Promise.resolve({data:[]}), api<AuthResponse>('/auth/me')]);
 return { records:lists.flat().map(normalize), team:team.data, audit:audit.data, company:me.company };
}
// Exact code or QR first, then the closest matches from the vector index (Qdrant), in any module or one.
export const searchRecords = async (q: string, kind?: string) => (await api<Reply<ERPRecord[]>>(`/search?q=${encodeURIComponent(q)}${kind ? `&kind=${kind}` : ''}`)).data.map(normalize);
// Photos are shrunk in the browser (longest side 1600 px, JPEG) so uploads stay small and quick.
export async function shrinkImage(file: File): Promise<Blob> {
 let bitmap: ImageBitmap;
 try { bitmap = await createImageBitmap(file); } catch { throw new Error(`${file.name} is not an image this browser can read. Use a JPEG, PNG or WebP photo.`); }
 const scale = Math.min(1, 1600 / Math.max(bitmap.width, bitmap.height));
 const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(bitmap.width * scale), height: Math.round(bitmap.height * scale) });
 const g = canvas.getContext('2d')!;
 // JPEG has no transparency: a transparent PNG (a signature) would otherwise turn black.
 g.fillStyle = '#fff'; g.fillRect(0, 0, canvas.width, canvas.height);
 g.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
 bitmap.close();
 for (const quality of [0.85, 0.7, 0.5]) { const blob = await new Promise<Blob | null>(done => canvas.toBlob(done, 'image/jpeg', quality)); if (blob && blob.size < 4_500_000) return blob; }
 throw new Error('This image is too detailed to upload. Try a smaller photo.');
}
