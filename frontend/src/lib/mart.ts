import { api, type Reply } from './api';
import { domain, martHost, onMart } from './site';
import type { BusinessCard, CompanyCard, MartProduct, Post, TagCount } from './posts.svelte';
// Public AnnexMart (backend martpublic.go, martsite.go): what anyone sees, signed in or not. It has its own address,
// annexmart.<the domain's parent> (annexmart.anxme.in for one.anxme.in; DOMAIN_MART when set), a site of its own without the
// workspace: / the feed, /explore, /reels, /tags/<tag>, /p/<post> and /<handle> a business's profile. Without a domain
// (development) it is also the app's /m and below. Only public profiles show their posts, reels and products; a private one
// shows who it is. Liking, following, sharing and messaging take an AnnexOne account: signing in and registering are the app's
// (martgate.svelte.ts asks).
export interface MartProfile { company: CompanyCard; bio: string; link?: string; private: boolean; followers: number; following: number; posts: number; reels: number; products: number; items: Post[]; next: string; tags: TagCount[] }

export { martHost, onMart };
const port = location.port ? `:${location.port}` : '';
/** A path within AnnexMart as this page links to it: its own on AnnexMart's address, /m and below on the app's. */
export const martPath = (p = '/') => onMart ? p : `/m${p === '/' ? '' : p}`;
/** AnnexMart's address of a path, for sharing and for links from the workspace. */
export const martLink = (p = '/') => domain ? `https://${martHost}${p}` : onMart ? `${location.origin}${p}` : `${location.origin}${martPath(p)}`;
/** The app's address of a path (signing in, registering, a business inside AnnexOne). */
export const appLink = (p: string) => !onMart ? p : domain ? `https://${domain}${p}` : `${location.protocol}//localhost${port}${p}`;
/** Sign in (or register) at the app, coming back to next inside AnnexOne afterwards. */
export const signInLink = (next = '/profile', register = false) => appLink(`/${register ? 'register' : 'login'}?next=${encodeURIComponent(next)}`);

export const martHome = () => api<Reply<{ reels: Post[]; tags: TagCount[]; businesses: BusinessCard[] }>>('/public/mart').then(r => r.data);
export const martFeed = (q: { kind?: 'reel' | 'image'; before?: string } = {}) => {
 const params = new URLSearchParams(Object.entries(q).filter(([, v]) => v) as [string, string][]).toString();
 return api<Reply<{ items: Post[]; next: string }>>(`/public/mart/feed${params ? `?${params}` : ''}`).then(r => r.data);
};
export const martPost = (id: string) => api<Reply<{ post: Post; company: CompanyCard }>>(`/public/mart/p/${encodeURIComponent(id)}`).then(r => r.data);
export const martSearch = (q: string) => api<Reply<BusinessCard[]>>(`/public/mart/search?q=${encodeURIComponent(q)}`).then(r => r.data);
export const martProfile = (slug: string, q: { kind?: string; tag?: string; before?: string } = {}) => {
 const params = new URLSearchParams(Object.entries(q).filter(([, v]) => v) as [string, string][]).toString();
 return api<Reply<MartProfile>>(`/public/mart/u/${encodeURIComponent(slug)}${params ? `?${params}` : ''}`).then(r => r.data);
};
export const martProducts = (slug: string) => api<Reply<MartProduct[]>>(`/public/mart/u/${encodeURIComponent(slug)}/products`).then(r => r.data);
export const martTag = (tag: string, before?: string) => api<Reply<{ tag: string; items: Post[]; next: string }>>(`/public/mart/tags/${encodeURIComponent(tag)}${before ? `?before=${encodeURIComponent(before)}` : ''}`).then(r => r.data);
export const martMedia = (p: Post, n = 0, small = false) => `/api/public/mart/media/${p.id}/${n}${small && p.media[n]?.thumb ? '?size=thumb' : ''}`;
export const martImage = (slug: string, id: string, small = true) => `/api/public/mart/u/${encodeURIComponent(slug)}/images/${id}${small ? '?size=thumb' : ''}`;
export const martLogo = (slug?: string, logo?: string) => slug && logo ? martImage(slug, 'logo') : '';
