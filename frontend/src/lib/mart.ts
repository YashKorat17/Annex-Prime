import { api, type Reply } from './api';
import type { BusinessCard, CompanyCard, MartProduct, Post, TagCount } from './posts.svelte';
// Public AnnexMart (backend martpublic.go): what anyone sees, signed in or not, at /m (the directory), /m/<slug> (a business's profile)
// and /m/tags/<tag>. Only public profiles show their posts, reels and products; a private one shows who it is.
export interface MartProfile { company: CompanyCard; bio: string; link?: string; private: boolean; followers: number; following: number; posts: number; reels: number; products: number; items: Post[]; next: string; tags: TagCount[] }
export const martHome = () => api<Reply<{ reels: Post[]; tags: TagCount[]; businesses: BusinessCard[] }>>('/public/mart').then(r => r.data);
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
