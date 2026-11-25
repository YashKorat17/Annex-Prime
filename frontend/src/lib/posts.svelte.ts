import { api, sendFile, sendPart, shrinkImage, thumbImage, type Reply } from './api';
import { martLink } from './mart';
// Business profiles, as on Instagram (backend posts.go): photo posts (up to 10 at once), reels (videos of any length) and stories
// (photos and videos for 24 hours; a long video becomes one-minute parts), each with a caption and hashtags. Every business on
// AnnexOne sees a public profile; a private one shows to its network (customers and suppliers on AnnexOne) and the businesses it
// follows (follows.go). The overview shows the stories of the network and the businesses followed as a row of rings (StoryBar),
// the customer list rings each customer whose story is live, and either opens the story viewer (StoryViewer, mounted once in
// App) or the profile (/profile/<company>). Reels are ranked for the business (reels.go).

export type PostKind = 'image' | 'reel' | 'story';
export interface PostMedia { type: string; size: number; thumb: boolean; video: boolean; length?: number }
// A story that is a part of a longer video plays clip (seconds of the file); part counts from 1 of parts.
export interface Post { id: string; tid: string; kind: PostKind; media: PostMedia[]; caption: string; tags: string[]; at: string; expiresAt?: string; editedAt?: string; byName?: string; views?: number; likes?: number; liked?: boolean; verified?: boolean; slug?: string; mine?: boolean; seen?: boolean; company?: string; logo?: string; city?: string; clip?: { from: number; to: number }; part?: number; parts?: number; group?: string; following?: boolean; followsYou?: boolean }
// slug: the business's handle (its company ID), its public AnnexMart address /m/<slug>; verified: the badge root gives (annexmart.go).
export interface CompanyCard { id: string; name: string; slug?: string; logo?: string; city?: string; state?: string; verified?: boolean }
export interface Relation { following: boolean; followsYou: boolean; network: boolean }
export interface BusinessCard extends CompanyCard, Relation { mine?: boolean; followers?: number }
export interface StoryRing extends CompanyCard { mine: boolean; seen: boolean; latest: string; stories: Post[] }
// locked: a private profile the business may not see yet; it shows who it is and its counts, and Follow.
// link: one web address under the bio; products: how many products it shows; blocked: this business blocked it.
export interface Profile { company: CompanyCard; mine: boolean; canPost: boolean; canFollow: boolean; private: boolean; bio: string; link?: string; products?: number; blocked?: boolean; followers: number; following: number; relation: Relation; locked?: boolean; posts: number; reels: number; stories: Post[]; items: Post[]; next: string; tags: { tag: string; n: number }[] }
export interface Viewer { name: string; company: string; logo?: string; at: string }

export const mediaSrc = (p: Post, n = 0, small = false) => `/api/posts/${p.id}/media/${n}${small && p.media[n]?.thumb ? '?size=thumb' : ''}`;
export const logoSrc = (logo?: string) => logo ? `/api/images/${logo}?size=thumb` : '';
export const initials = (name: string) => name.split(/\s+/).filter(Boolean).slice(0, 2).map(w => w[0]!.toUpperCase()).join('') || '?';
export const ago = (at: string) => {
 const s = Math.max(0, (Date.now() - Date.parse(at)) / 1000);
 if (s < 60) return 'just now';
 if (s < 3600) return `${Math.floor(s / 60)}m`;
 if (s < 86400) return `${Math.floor(s / 3600)}h`;
 if (s < 7 * 86400) return `${Math.floor(s / 86400)}d`;
 return new Intl.DateTimeFormat('en-IN', { day: 'numeric', month: 'short', year: Date.parse(at) < Date.now() - 300 * 86400000 ? 'numeric' : undefined }).format(new Date(at));
};
// A caption in parts: plain text and #hashtags, so each tag links to its page (/tags/<tag>).
export const captionParts = (caption: string) => caption.split(/(#[\p{L}\p{M}\p{N}_]+)/u).filter(Boolean).map(text => ({ text, tag: text.startsWith('#') ? text.slice(1).toLowerCase() : '' }));

// The story row and which customer is which business (customer record ID → company), shared by the overview and the customer list.
export const stories = $state<{ rings: StoryRing[]; parties: Record<string, string>; loaded: boolean; error: string }>({ rings: [], parties: {}, loaded: false, error: '' });
let loading: Promise<void> | null = null;
export function loadStories(force = false) {
 if (loading && !force) return loading;
 loading = api<Reply<{ rings: StoryRing[]; parties: Record<string, string> }>>('/posts/stories').then(r => {
  stories.rings = r.data.rings; stories.parties = r.data.parties ?? {}; stories.loaded = true; stories.error = '';
 }).catch(e => { stories.error = (e as Error).message; }).finally(() => { loading = null; });
 return loading;
}
// The ring of a customer, when they are a business of the network with a live story.
export const ringOf = (customerId: string) => { const tid = stories.parties[customerId]; return tid ? stories.rings.find(r => r.id === tid && r.stories.length) : undefined; };
export const profileOf = (customerId: string) => stories.parties[customerId];

// The story viewer: the rings it plays through and the one open.
export const viewer = $state<{ rings: StoryRing[]; ring: number; story: number }>({ rings: [], ring: -1, story: 0 });
export function openStories(rings: StoryRing[], ring: number) {
 const r = rings[ring]; if (!r?.stories.length) return;
 // A ring opens at its first story not yet seen.
 const first = r.stories.findIndex(s => !s.seen);
 viewer.rings = rings; viewer.ring = ring; viewer.story = first < 0 ? 0 : first;
}
export const closeStories = () => { viewer.ring = -1; };
// Opening a story counts it once for its owner (the story.seen event); it shows as seen here at once.
export function markSeen(p: Post) {
 if (p.seen || p.mine) return;
 p.seen = true;
 for (const r of stories.rings) { const s = r.stories.find(x => x.id === p.id); if (s) s.seen = true; r.seen = r.stories.every(x => x.seen); }
 void api(`/posts/${p.id}/seen`, 'POST').catch(() => {});
}

export const getProfile = (tid: string, q: { kind?: string; tag?: string; before?: string } = {}) => {
 const params = new URLSearchParams(Object.entries(q).filter(([, v]) => v) as [string, string][]).toString();
 return api<Reply<Profile>>(`/posts/profile/${tid}${params ? `?${params}` : ''}`).then(r => r.data);
};
export const getTag = (tag: string, before?: string) => api<Reply<{ tag: string; items: Post[]; next: string }>>(`/posts/tags/${encodeURIComponent(tag)}${before ? `?before=${encodeURIComponent(before)}` : ''}`).then(r => r.data);
// Reels ranked for the business, a few at a time (the API sends six): cursor goes on through one ranking; first puts a reel sent
// in a message at the top. network: how many businesses the business follows or trades with, so an empty feed can say why.
export const getReels = (cursor?: string, first?: string) => {
 const q = new URLSearchParams(Object.entries({ cursor, first }).filter(([, v]) => v) as [string, string][]).toString();
 return api<Reply<{ items: Post[]; next: string; network: number }>>(`/posts/reels${q ? `?${q}` : ''}`).then(r => r.data);
};
// How long a reel was watched before it left the screen: it ranks the reel and teaches the business's taste.
export const watched = (id: string, seconds: number, whole: boolean) => { void api(`/posts/${id}/watch`, 'POST', { seconds: Math.min(6 * 3600, Math.round(seconds * 10) / 10), whole }).catch(() => {}); };
// Following (backend follows.go).
export const follow = (tid: string) => api<Reply<Relation>>(`/posts/follow/${tid}`, 'POST');
export const unfollow = (tid: string) => api<Reply<Relation>>(`/posts/follow/${tid}`, 'DELETE');
export const removeFollower = (tid: string) => api<Reply>(`/posts/followers/${tid}`, 'DELETE');
export const getFollows = (tid: string, list: 'followers' | 'following') => api<Reply<BusinessCard[]>>(`/posts/profile/${tid}/follows?list=${list}`).then(r => r.data);
export const discover = (q = '') => api<Reply<BusinessCard[]>>(`/posts/discover${q ? `?q=${encodeURIComponent(q)}` : ''}`).then(r => r.data);
export const saveProfile = (isPrivate: boolean, bio: string, link = '') => api<Reply<{ private: boolean; bio: string; link: string }>>('/posts/profile', 'PUT', { private: isPrivate, bio, link });
// The button a business shows another: Follow, Follow back, or Following.
export const followLabel = (r: Partial<Relation>) => r.following ? 'Following' : r.followsYou ? 'Follow back' : 'Follow';
export const getViews = (id: string) => api<Reply<Viewer[]>>(`/posts/${id}/views`);
export const editPost = (id: string, caption: string, tags: string) => api<Reply<Post>>(`/posts/${id}`, 'PATCH', { caption, tags });
export const deletePost = (id: string) => api<Reply>(`/posts/${id}`, 'DELETE');

// A video's length, and its cover: the frame a moment in, as a small JPEG.
export function videoInfo(file: File): Promise<{ seconds: number; cover: Blob | null }> {
 return new Promise(done => {
  const url = URL.createObjectURL(file), v = document.createElement('video');
  let seconds = 0;
  const finish = (cover: Blob | null) => { URL.revokeObjectURL(url); done({ seconds, cover }); };
  v.muted = true; v.playsInline = true; v.preload = 'auto';
  v.onloadedmetadata = () => { seconds = v.duration; v.currentTime = Math.min(1, v.duration / 2 || 0); };
  v.onseeked = () => {
   const scale = Math.min(1, 480 / Math.max(v.videoWidth, v.videoHeight || 1));
   const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(v.videoWidth * scale) || 270, height: Math.round(v.videoHeight * scale) || 480 });
   try { canvas.getContext('2d')!.drawImage(v, 0, 0, canvas.width, canvas.height); canvas.toBlob(b => finish(b && b.size < 500_000 ? b : null), 'image/jpeg', 0.7); } catch { finish(null); }
  };
  // A video this browser cannot play (an iPhone's HEVC on some PCs) still uploads, without a cover.
  v.onerror = () => finish(null);
  setTimeout(() => finish(null), 15000);
  v.src = url;
 });
}

// Videos have no length limit, up to 2 GB a file; a story video longer than storyPart seconds becomes parts of that length.
export const limits = { photos: 10, storyFiles: 10, videoBytes: 2 * 1024 ** 3, storyPart: 60, caption: 2200 };
export const isVideoFile = (f: File) => f.type.startsWith('video/') || /\.(mp4|mov|webm|m4v)$/i.test(f.name);
// How many stories a list of files makes, a long video's parts counted.
export const storyCount = (seconds: number[]) => seconds.reduce((n, s) => n + (s > limits.storyPart + 0.5 ? Math.ceil((s - 0.5) / limits.storyPart) : 1), 0);

// upload sends one file in parts (backend uploads.go): through Cloudflare a request carries at most 100 MB, and a dropped
// connection costs one part, tried again up to four times. progress gets the bytes sent so far. Gives the upload's ID.
async function upload(blob: Blob, progress: (sent: number) => void): Promise<string> {
 const start = await api<Reply<{ id: string; chunk: number }>>('/posts/uploads', 'POST', { size: blob.size });
 const { id, chunk } = start.data;
 let at = 0, tries = 0;
 while (at < blob.size) {
  const end = Math.min(blob.size, at + chunk);
  try {
   const r = await sendPart(`/posts/uploads/${id}?offset=${at}`, blob.slice(at, end), loaded => progress(at + loaded));
   at = r.status === 409 ? r.received : end; tries = 0;
   progress(at);
  } catch (e) {
   if (++tries > 4 || (e as { status?: number }).status && (e as { status: number }).status < 500) { void api(`/posts/uploads/${id}`, 'DELETE').catch(() => {}); throw e; }
   await new Promise(r => setTimeout(r, 1000 * 2 ** tries));
  }
 }
 return id;
}

// publish sends a post: photos are shrunk here (1600 px JPEG) with a small copy each, a video goes as it is with its cover and
// its length (a story splits a long one by it). Every file goes up in parts first; the post then names the uploads.
export async function publish(kind: PostKind, files: File[], caption: string, tags: string, progress: (percent: number) => void) {
 const prepared: { blob: Blob; thumb: Blob | null; seconds: number }[] = [];
 for (const file of files) {
  if (isVideoFile(file)) {
   if (file.size > limits.videoBytes) throw new Error(`${file.name} is over 2 GB. Trim it or send a shorter video.`);
   const { seconds, cover } = await videoInfo(file);
   prepared.push({ blob: file, thumb: cover, seconds });
  } else {
   const photo = await shrinkImage(file);
   prepared.push({ blob: photo, thumb: await thumbImage(photo), seconds: 0 });
  }
 }
 const total = prepared.reduce((n, p) => n + p.blob.size, 0) || 1;
 let done = 0;
 const form = new FormData();
 form.set('kind', kind); form.set('caption', caption); form.set('tags', tags);
 for (const [i, p] of prepared.entries()) {
  const id = await upload(p.blob, sent => progress(Math.min(99, Math.round((done + sent) * 100 / total))));
  done += p.blob.size;
  form.append('upload', id);
  form.append('seconds', p.seconds ? String(Math.round(p.seconds * 100) / 100) : '0');
  if (p.thumb) form.append('thumb', p.thumb, `thumb-${i}.jpg`);
  else form.append('thumb', new Blob([]), `none-${i}.jpg`);
 }
 progress(100);
 return sendFile<Reply<Post>>('/posts', form, () => {});
}

// AnnexMart (backend annexmart.go): likes, blocks, products and contact of a profile, trending hashtags, the public address.
export const like = (id: string, on: boolean) => api<Reply<{ liked: boolean; likes: number }>>(`/posts/${id}/like`, on ? 'POST' : 'DELETE').then(r => r.data);
export async function toggleLike(p: Post) {
 const on = !p.liked; p.liked = on; p.likes = Math.max(0, (p.likes ?? 0) + (on ? 1 : -1));
 try { const r = await like(p.id, on); p.liked = r.liked; p.likes = r.likes; } catch (e) { p.liked = !on; p.likes = Math.max(0, (p.likes ?? 0) + (on ? -1 : 1)); throw e; }
}
export const block = (tid: string) => api<Reply>(`/posts/block/${tid}`, 'POST');
export const unblock = (tid: string) => api<Reply>(`/posts/block/${tid}`, 'DELETE');
export const blockedList = () => api<Reply<CompanyCard[]>>('/posts/blocked').then(r => r.data);
export interface MartProduct { id: string; name: string; category?: string; metal?: string; purity?: string; notes?: string; images: string[]; inStock: boolean }
export const profileProducts = (tid: string) => api<Reply<MartProduct[]>>(`/posts/profile/${tid}/products`).then(r => r.data);
export interface Contact { name: string; phone: string; email: string; address: string; city: string; state: string; pincode: string; gstin: string; username: string; customerId: string }
export const profileContact = (tid: string) => api<Reply<Contact>>(`/posts/profile/${tid}/contact`).then(r => r.data);
export interface TagCount { tag: string; n: number }
export const trending = () => api<Reply<TagCount[]>>('/posts/trending').then(r => r.data);
// The public address of a profile, which anyone may open and search engines index.
export const martUrl = (slug?: string) => martLink(slug ? `/${slug}` : '/');
// Share a profile: the phone's share sheet where there is one, else the link is copied.
export async function shareProfile(name: string, slug?: string) {
 const url = martUrl(slug);
 if (navigator.share) { try { await navigator.share({ title: `${name} on AnnexMart`, url }); return 'Shared'; } catch (e) { if ((e as Error).name === 'AbortError') return ''; } }
 await navigator.clipboard?.writeText(url);
 return 'Profile link copied';
}
