<script lang="ts">
 import { Menu, MonitorDown, X } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { martLink } from '$lib/mart';
 import { route } from '$lib/router.svelte';
 import { appVersion } from '$lib/api';
 import type { SitePage } from '$lib/routes';
 import Landing from './Landing.svelte';
 import Plans from './Plans.svelte';
 import Downloads from './Downloads.svelte';
 import Legal from './Legal.svelte';
 import LanguageSwitch from '../LanguageSwitch.svelte';
 import { gates, loadSiteFlags } from '$lib/gates.svelte';
 // The public site for someone signed out: the home page, plans, downloads, privacy and terms, each at its own address
 // (routes.ts). Signed in, plans, downloads and the legal pages open inside the workspace instead (App.svelte).
 let { page }: { page: SitePage | 'missing' } = $props();
 let open = $state(false);
 // The menu on a phone closes when the page changes.
 $effect(() => { void route.path; open = false; });
 // AnnexOne Desktop (/downloads) is open to anyone: the installer downloads without signing in.
 // Plans shows only while root keeps the Plans page open (root console → Plans).
 void loadSiteFlags();
 const links = $derived([{ href: '/#features', label: 'Features' }, { href: '/#video', label: 'See it work' }, ...(gates.plans ? [{ href: '/plans', label: 'Plans' }] : []), { href: martLink('/'), label: 'AnnexMart' }, { href: '/downloads', label: 'AnnexOne Desktop', icon: true }]);
 const current = (href: string) => href === route.path ? 'page' : undefined;
</script>

<div class="flex min-h-dvh flex-col bg-white text-black">
 <a href="#site-main" class="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded focus:bg-black focus:px-3 focus:py-2 focus:text-white">Skip to content</a>
 <header class="sticky top-0 z-40 border-b bg-white/90 pt-(--safe-top) backdrop-blur">
  <div class="mx-auto flex h-16 max-w-6xl items-center gap-6 px-4 sm:px-6">
   <a href="/" class="flex items-center gap-2.5" aria-label="AnnexOne home"><img src="/brand.svg" alt="" class="size-7"/><span class="text-lg font-semibold tracking-tight">AnnexOne</span></a>
   <nav aria-label="Site" class="hidden items-center gap-1 text-sm md:flex">
    {#each links as l (l.href)}<a href={l.href} aria-current={current(l.href)} class="inline-flex items-center gap-1.5 rounded-md px-3 py-2 text-muted-foreground transition-colors hover:text-black aria-[current=page]:font-medium aria-[current=page]:text-black">{#if l.icon}<MonitorDown class="size-4"/>{/if}{l.label}</a>{/each}
   </nav>
   <LanguageSwitch class="-mr-3 ml-auto sm:mr-0" label/>
   <div class="hidden items-center gap-2 sm:flex">
    <Button href="/login" variant="ghost">Sign in</Button>
    <Button href="/register">Create account</Button>
   </div>
   <Button variant="ghost" size="icon" class="md:hidden" aria-expanded={open} aria-controls="site-menu" aria-label={open?'Close menu':'Open menu'} onclick={()=>open=!open}>{#if open}<X/>{:else}<Menu/>{/if}</Button>
  </div>
  {#if open}<nav id="site-menu" aria-label="Site" class="grid gap-1 border-t px-4 py-3 md:hidden">
   {#each links as l (l.href)}<a href={l.href} aria-current={current(l.href)} class="flex items-center gap-2 rounded-md px-3 py-2.5 aria-[current=page]:bg-muted aria-[current=page]:font-medium">{#if l.icon}<MonitorDown class="size-4"/>{/if}{l.label}{#if l.icon}<span class="ml-auto text-xs text-muted-foreground">No sign-in needed</span>{/if}</a>{/each}
   <div class="mt-2 grid grid-cols-2 gap-2 sm:hidden"><Button href="/login" variant="outline">Sign in</Button><Button href="/register">Create account</Button></div>
  </nav>{/if}
 </header>

 <main id="site-main" class="flex-1">
  {#if page === 'home'}<Landing/>
  {:else if page === 'plans' && gates.plans}<div class="mx-auto max-w-6xl px-4 py-12 sm:px-6 sm:py-16"><Plans/></div>
  {:else if page === 'plans'}<div class="mx-auto grid max-w-xl justify-items-start gap-4 px-4 py-24 sm:px-6">{#if gates.loaded}<h1 class="text-xl font-semibold">Plans are not open yet</h1><p class="text-muted-foreground">AnnexOne does not take payments for plans yet. Create an account to start, or ask AnnexOne which plan suits your business.</p><div class="flex flex-wrap gap-2"><Button href="/register">Create account</Button><Button href="/" variant="outline">Home</Button></div>{/if}</div>
  {:else if page === 'downloads'}<div class="mx-auto max-w-6xl px-4 py-12 sm:px-6 sm:py-16"><Downloads/></div>
  {:else if page === 'privacy' || page === 'terms'}<div class="mx-auto max-w-3xl px-4 py-12 sm:px-6 sm:py-16"><Legal {page}/></div>
  {:else}<div class="mx-auto grid max-w-xl justify-items-start gap-4 px-4 py-24 sm:px-6"><p class="text-5xl font-semibold tracking-tight tabular-nums">404</p><h1 class="text-xl font-semibold">This page does not exist</h1><p class="text-muted-foreground">The address may be mistyped, or the page moved. Pages of your company open after you sign in.</p><div class="flex flex-wrap gap-2"><Button href="/">Go to the home page</Button><Button href="/login" variant="outline">Sign in</Button></div></div>{/if}
 </main>

 <footer class="border-t">
  <div class="mx-auto grid max-w-6xl gap-10 px-4 py-12 sm:grid-cols-[1.4fr_repeat(3,1fr)] sm:px-6">
   <div class="grid content-start gap-3">
    <a href="/" class="flex items-center gap-2.5"><img src="/brand.svg" alt="" class="size-6"/><span class="font-semibold">AnnexOne</span></a>
    <p class="max-w-xs text-sm text-muted-foreground">Stock, billing, payments and workshop books for jewellers, bullion dealers and makers.</p>
   </div>
   <nav aria-label="Product" class="grid content-start gap-2 text-sm"><h2 class="font-medium">Product</h2><a class="text-muted-foreground hover:text-black" href="/#features">Features</a><a class="text-muted-foreground hover:text-black" href="/#fine">Fine calculator</a>{#if gates.plans}<a class="text-muted-foreground hover:text-black" href="/plans">Plans</a>{/if}<a class="text-muted-foreground hover:text-black" href={martLink('/')}>AnnexMart</a><a class="text-muted-foreground hover:text-black" href="/downloads">AnnexOne Desktop</a></nav>
   <nav aria-label="Account" class="grid content-start gap-2 text-sm"><h2 class="font-medium">Account</h2><a class="text-muted-foreground hover:text-black" href="/login">Sign in</a><a class="text-muted-foreground hover:text-black" href="/register">Create account</a><a class="text-muted-foreground hover:text-black" href="/forgot-password">Reset password</a></nav>
   <nav aria-label="Legal" class="grid content-start gap-2 text-sm"><h2 class="font-medium">Legal</h2><a class="text-muted-foreground hover:text-black" href="/privacy">Privacy</a><a class="text-muted-foreground hover:text-black" href="/terms">Terms</a></nav>
  </div>
  <div class="mx-auto flex max-w-6xl flex-wrap justify-between gap-2 border-t px-4 py-5 text-xs text-muted-foreground sm:px-6 pb-[calc(1.25rem+var(--safe-bottom))]"><span>© {new Date().getFullYear()} AnnexOne</span><span>Version {appVersion}</span></div>
 </footer>
</div>
