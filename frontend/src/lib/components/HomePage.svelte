<script lang="ts">
 import { onMount } from 'svelte';
 import {
  Printer,
  Download,
  ShieldCheck,
  Gem,
  Zap,
  Check,
  ArrowRight,
  Laptop,
  Smartphone,
  FileText,
  Lock,
  ChevronDown,
  ChevronRight,
  Scale,
  RefreshCw,
  BarChart3,
  Database,
  Layers,
  Sparkles,
  Building2,
  Workflow,
  HelpCircle,
  ExternalLink,
  Tag,
  Cable,
  CheckCircle2,
  Cpu,
  Boxes,
  Compass,
  ArrowUpRight
 } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { route, go } from '$lib/router.svelte';
 import type { User, Company } from '$lib/types';

 let { user, company }: { user?: User | null; company?: Company | null } = $props();

 type TabKey = 'overview' | 'plans' | 'downloads' | 'privacy' | 'terms';
 let activeTab = $state<TabKey>('overview');
 let billingAnnual = $state(true);
 let openFaq = $state<number | null>(null);

 // Sync route path with active tab
 $effect(() => {
  const p = route.path;
  if (p === '/plans' || p === '/pricing') activeTab = 'plans';
  else if (p === '/downloads' || p === '/download') activeTab = 'downloads';
  else if (p === '/privacy') activeTab = 'privacy';
  else if (p === '/terms') activeTab = 'terms';
  else if (p === '/' || p === '/home') activeTab = 'overview';
 });

 function setTab(t: TabKey) {
  activeTab = t;
  const pathMap: Record<TabKey, string> = {
   overview: user ? '/home' : '/',
   plans: '/plans',
   downloads: '/downloads',
   privacy: '/privacy',
   terms: '/terms'
  };
  go(pathMap[t]);
  if (typeof window !== 'undefined') window.scrollTo({ top: 0, behavior: 'smooth' });
 }

 const stats = [
  { value: '0.001 g', label: 'Milligram Precision', sub: 'Calculated to the 3rd decimal' },
  { value: '99.99%', label: 'Purity Touch Engine', sub: 'Touch % & wastage balance' },
  { value: '< 250 ms', label: 'Instant Print Speed', sub: 'Zero-dialog thermal printing' },
  { value: 'ECDSA P-256', label: 'Device Key Hardware Security', sub: 'Non-exportable IndexedDB keys' }
 ];

 const plans = [
  {
   id: 'starter',
   name: 'Starter Retailer',
   badge: 'Single Showroom',
   desc: 'Perfect for standalone jewellery retailers and single-counter shops needing accurate purity billing and thermal print receipts.',
   monthlyPrice: 2499,
   annualPrice: 1999,
   features: [
    '2 Team Members (Owner & Staff)',
    '1 Registered Company / Firm',
    'Milligram-level Gold & Silver Billing',
    'Retail & Wholesale GST Invoices',
    'Thermal & A4 PDF Invoices & Slips',
    'Customer Ledger & Account Statements',
    'Basic Barcode Tag Printing',
    'Automated Daily Backups (7 Days Retained)',
    'Standard Email Support'
   ],
   popular: false,
   cta: 'Start 14-Day Free Trial'
  },
  {
   id: 'growth',
   name: 'Professional Jeweller',
   badge: 'Most Popular',
   desc: 'Designed for high-volume jewellery retailers, wholesalers, and manufacturing workshops requiring hardware integration and Karigar management.',
   monthlyPrice: 5999,
   annualPrice: 4999,
   features: [
    'Up to 10 Team Members (Custom Roles)',
    'Up to 5 Multi-Firm Companies under 1 Account',
    'AnnexPrime Printing Desktop Application Included',
    'Instant Print Engine (Zero-Dialog Printing)',
    'RS-232 / COM Port Weighing Scale Live Streaming',
    'Karigar Manufacturing Work Orders & Wages',
    'Smart Storage Racks with QR Auditing',
    'Custom Purity Touch Ranges & Low-Stock Alerts',
    'Annex Ecosystem (AES) Invoice Sharing',
    'Annex Reminder (Salaries, Vendor Dues, Cheques)',
    'Priority Phone & WhatsApp Support'
   ],
   popular: true,
   cta: 'Start with Growth'
  },
  {
   id: 'enterprise',
   name: 'Enterprise Chain & Factory',
   badge: 'Bullion & Multi-Branch',
   desc: 'For multi-branch retail chains, large jewellery manufacturing units, bullion merchants, and enterprises needing custom deployment.',
   monthlyPrice: 15999,
   annualPrice: 12999,
   features: [
    'Unlimited Team Members & Multi-Branch Access',
    'Unlimited Companies & Consolidated Ledgers',
    'Dedicated Cloud Database or On-Premise Deployment',
    'High-Speed Multi-Scale Counter Support',
    'RFID Tag Integration & High-Density QR Racks',
    'Advanced Bullion Fine Cut & Metal Hedging Math',
    'REST API & Webhooks Access',
    '99.95% Guaranteed Uptime SLA',
    'Dedicated Technical Account Manager',
    'Custom Migration from Tally, Wings, or Legacy ERP'
   ],
   popular: false,
   cta: 'Contact Enterprise Sales'
  }
 ];

 const faqs = [
  {
   q: 'What is the AnnexPrime Printing application?',
   a: 'AnnexPrime Printing is our native high-speed desktop companion application for Windows. It runs quietly in your system tray, connecting directly to your thermal receipt printers, barcode tag printers (TSC, Zebra, Argox), and digital weighing scales via RS-232 COM ports. It provides sub-second "Instant Print" without popping up browser print dialogs, and streams live scale weights directly into your invoice screens.'
  },
  {
   q: 'Why does AnnexPrime use browser Device Keys and M-Pins?',
   a: 'In a busy jewellery shop, staff frequently switch counters or computers. Standard passwords can easily be shoulder-surfed or leaked. AnnexPrime generates an ECDSA P-256 cryptographic key pair directly inside the browser’s non-exportable IndexedDB storage. Every 6-digit M-Pin entry is signed using this local hardware/software key, meaning stolen credentials or copied network packets cannot be used from any unauthorized browser.'
  },
  {
   q: 'Can AnnexPrime stream live weight from our digital weighing scales?',
   a: 'Yes! When you run AnnexPrime Printing on the computer connected to your digital scale (e.g., CAS, Sartorius, Essae, Ohaus, Citizen), it reads the RS-232 serial COM port in real-time. It automatically strips header/trailer characters and transmits the exact milligram weight via Server-Sent Events (SSE) directly into the product creation and billing fields in AnnexPrime.'
  },
  {
   q: 'How does AnnexPrime handle multi-metal businesses (Gold, Silver, Platinum)?',
   a: 'AnnexPrime was built ground-up for the precious metals trade. Each metal maintains its own fine balances, purity touch percentages, wastage basis points, and stock lines. You can switch between Gold, Silver, and custom alloys (like Brass or Imitation metals) in a single click from the workspace header.'
  },
  {
   q: 'Can we manage Karigars (goldsmiths) and manufacturing work orders?',
   a: 'Yes. AnnexPrime includes full manufacturing workflow tracking (Processes & Works). You can define templates (e.g. Casting, Wax, Diamond Setting, Polishing), issue metal by weight and touch, track metal loss, calculate Karigar wages by piece or by gram, and generate printable Karigar job slips.'
  }
 ];

 function toggleFaq(i: number) {
  openFaq = openFaq === i ? null : i;
 }

 function triggerDownload(platform: 'windows' | 'mac' | 'linux') {
  // Direct trigger or guidance
  const urlMap = {
   windows: '/downloads/AnnexPrime-Printing-Setup-v2.4.0.exe',
   mac: '/downloads/AnnexPrime-Printing-v2.4.0.dmg',
   linux: '/downloads/AnnexPrime-Printing-v2.4.0.AppImage'
  };
  const a = document.createElement('a');
  a.href = urlMap[platform];
  a.setAttribute('download', `AnnexPrime-Printing-${platform}`);
  // In demo mode or if file not statically hosted, fallback gracefully
  try {
   a.click();
  } catch {
   /* handled */
  }
 }
</script>

<div class="min-h-dvh bg-white text-zinc-950 font-sans selection:bg-amber-100 selection:text-amber-900">
 <!-- Sticky Top Navigation Bar -->
 <header class="sticky top-0 z-40 border-b border-zinc-200/80 bg-white/90 backdrop-blur-md">
  <div class="mx-auto flex h-16 max-w-7xl items-center justify-between px-4 sm:px-6 lg:px-8">
   <!-- Brand Logo -->
   <button type="button" class="flex items-center gap-2.5 text-left transition hover:opacity-85" onclick={() => setTab('overview')}>
    <img src="/brand.svg" alt="AnnexPrime Logo" class="size-8" />
    <div>
     <span class="text-lg font-bold tracking-tight">AnnexPrime</span>
     <span class="hidden rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-semibold text-amber-900 sm:inline-block ml-1.5">ERP 2.0</span>
    </div>
   </button>

   <!-- Navigation Links -->
   <nav class="hidden md:flex items-center gap-1 text-sm font-medium text-zinc-600">
    <button type="button" class={['rounded-md px-3 py-1.5 transition', activeTab === 'overview' ? 'bg-zinc-100 text-zinc-950 font-semibold' : 'hover:bg-zinc-50 hover:text-zinc-950']} onclick={() => setTab('overview')}>
     Overview
    </button>
    <button type="button" class={['rounded-md px-3 py-1.5 transition', activeTab === 'plans' ? 'bg-zinc-100 text-zinc-950 font-semibold' : 'hover:bg-zinc-50 hover:text-zinc-950']} onclick={() => setTab('plans')}>
     Plans & Pricing
    </button>
    <button type="button" class={['rounded-md px-3 py-1.5 transition flex items-center gap-1.5', activeTab === 'downloads' ? 'bg-zinc-100 text-zinc-950 font-semibold' : 'hover:bg-zinc-50 hover:text-zinc-950']} onclick={() => setTab('downloads')}>
     <Printer class="size-4" />
     Download Apps
    </button>
    <button type="button" class={['rounded-md px-3 py-1.5 transition', activeTab === 'privacy' ? 'bg-zinc-100 text-zinc-950 font-semibold' : 'hover:bg-zinc-50 hover:text-zinc-950']} onclick={() => setTab('privacy')}>
     Privacy
    </button>
    <button type="button" class={['rounded-md px-3 py-1.5 transition', activeTab === 'terms' ? 'bg-zinc-100 text-zinc-950 font-semibold' : 'hover:bg-zinc-50 hover:text-zinc-950']} onclick={() => setTab('terms')}>
     Terms
    </button>
   </nav>

   <!-- Actions: User Auth or Dashboard -->
   <div class="flex items-center gap-2.5">
    {#if user}
     <div class="flex items-center gap-2">
      <span class="hidden sm:inline-block text-xs text-zinc-500">Signed in as <strong class="text-zinc-800">{user.name}</strong></span>
      <Button href="/" size="sm" class="bg-black hover:bg-zinc-800 text-white font-medium shadow-xs">
       Open Dashboard
       <ArrowRight class="ml-1.5 size-4" />
      </Button>
     </div>
    {:else}
     <Button href="/login" variant="ghost" size="sm" class="font-medium text-zinc-700 hover:text-black">
      Sign in
     </Button>
     <Button href="/register" size="sm" class="bg-black hover:bg-zinc-800 text-white font-medium shadow-xs">
      Register Free
      <ArrowRight class="ml-1.5 size-4" />
     </Button>
    {/if}
   </div>
  </div>

  <!-- Mobile Submenu Pills -->
  <div class="flex md:hidden border-t border-zinc-100 overflow-x-auto px-4 py-2 gap-2 text-xs">
   <button type="button" class={['whitespace-nowrap rounded-full px-3 py-1 font-medium transition', activeTab === 'overview' ? 'bg-black text-white' : 'bg-zinc-100 text-zinc-700']} onclick={() => setTab('overview')}>Overview</button>
   <button type="button" class={['whitespace-nowrap rounded-full px-3 py-1 font-medium transition', activeTab === 'plans' ? 'bg-black text-white' : 'bg-zinc-100 text-zinc-700']} onclick={() => setTab('plans')}>Plans & Pricing</button>
   <button type="button" class={['whitespace-nowrap rounded-full px-3 py-1 font-medium transition', activeTab === 'downloads' ? 'bg-black text-white' : 'bg-zinc-100 text-zinc-700']} onclick={() => setTab('downloads')}>Download Apps</button>
   <button type="button" class={['whitespace-nowrap rounded-full px-3 py-1 font-medium transition', activeTab === 'privacy' ? 'bg-black text-white' : 'bg-zinc-100 text-zinc-700']} onclick={() => setTab('privacy')}>Privacy</button>
   <button type="button" class={['whitespace-nowrap rounded-full px-3 py-1 font-medium transition', activeTab === 'terms' ? 'bg-black text-white' : 'bg-zinc-100 text-zinc-700']} onclick={() => setTab('terms')}>Terms</button>
  </div>
 </header>

 <!-- TAB 1: OVERVIEW & HOME LANDING PAGE -->
 {#if activeTab === 'overview'}
  <main>
   <!-- Hero Section with Animation & Glow -->
   <section class="relative overflow-hidden pt-12 pb-20 md:pt-20 md:pb-32 bg-gradient-to-b from-amber-50/40 via-white to-white">
    <!-- Background Animated Glow Accents -->
    <div class="pointer-events-none absolute -top-40 left-1/2 -z-10 h-[500px] w-[800px] -translate-x-1/2 rounded-full bg-gradient-to-tr from-amber-200/30 via-yellow-100/40 to-transparent blur-3xl"></div>
    <div class="pointer-events-none absolute top-1/2 right-0 -z-10 h-[400px] w-[500px] rounded-full bg-gradient-to-bl from-zinc-200/40 to-transparent blur-3xl"></div>

    <div class="mx-auto max-w-7xl px-4 sm:px-6 lg:px-8 text-center">
     <!-- Top Animated Badge -->
     <div class="inline-flex items-center gap-2 rounded-full border border-amber-300/80 bg-amber-50/80 px-3.5 py-1 text-xs font-semibold text-amber-900 shadow-xs animate-pulse mb-6">
      <Sparkles class="size-3.5 text-amber-600" />
      <span>Next-Generation Jewellery ERP & Manufacturing Cloud</span>
      <span class="size-1.5 rounded-full bg-amber-500"></span>
      <span class="text-[11px] font-normal text-amber-800">Version 2.0</span>
     </div>

     <!-- Main Title -->
     <h1 class="mx-auto max-w-4xl text-4xl sm:text-5xl lg:text-6xl font-extrabold tracking-tight text-zinc-950 leading-[1.15]">
      Gold and silver business, <br class="hidden sm:inline" />
      <span class="bg-gradient-to-r from-amber-600 via-amber-500 to-yellow-600 bg-clip-text text-transparent">weighed to the milligram.</span>
     </h1>

     <!-- Subtitle -->
     <p class="mx-auto mt-6 max-w-2xl text-base sm:text-lg text-zinc-600 leading-relaxed">
      The all-in-one ERP engineered specifically for bullion dealers, retail jewellers, and manufacturing karigars. Milligram stock by touch, instant thermal printing, live weighing scale streaming, and safe cryptographic M-Pins.
     </p>

     <!-- CTA Buttons -->
     <div class="mt-8 flex flex-wrap items-center justify-center gap-3 sm:gap-4">
      {#if user}
       <Button href="/" size="lg" class="h-12 px-7 text-base bg-black hover:bg-zinc-800 text-white font-semibold shadow-md">
        Open Workspace Dashboard
        <ArrowRight class="ml-2 size-5" />
       </Button>
      {:else}
       <Button href="/register" size="lg" class="h-12 px-7 text-base bg-black hover:bg-zinc-800 text-white font-semibold shadow-md">
        Get Started Free
        <ArrowRight class="ml-2 size-5" />
       </Button>
       <Button href="/login" variant="outline" size="lg" class="h-12 px-7 text-base font-semibold border-zinc-300 hover:bg-zinc-100">
        Sign in to Company
       </Button>
      {/if}
      <button type="button" class="inline-flex items-center gap-2 rounded-md border border-zinc-200 bg-white px-5 py-3 text-sm font-semibold text-zinc-800 shadow-xs hover:bg-zinc-50 transition" onclick={() => setTab('downloads')}>
       <Printer class="size-4 text-zinc-600" />
       Download Printing Tool
      </button>
     </div>

     <!-- Stats Strip -->
     <div class="mt-16 grid grid-cols-2 gap-4 sm:grid-cols-4 lg:gap-6 border-y border-zinc-200/80 bg-white/70 py-6 backdrop-blur-xs">
      {#each stats as s}
       <div class="px-2">
        <div class="text-2xl sm:text-3xl font-bold tracking-tight text-zinc-950">{s.value}</div>
        <div class="text-xs sm:text-sm font-semibold text-zinc-800 mt-0.5">{s.label}</div>
        <div class="text-[11px] text-zinc-500 mt-0.5">{s.sub}</div>
       </div>
      {/each}
     </div>
    </div>
   </section>

   <!-- Live Interactive Features Grid -->
   <section class="py-20 bg-zinc-50 border-t border-zinc-200/60">
    <div class="mx-auto max-w-7xl px-4 sm:px-6 lg:px-8">
     <div class="text-center max-w-2xl mx-auto mb-16">
      <h2 class="text-xs font-bold uppercase tracking-wider text-amber-700">Engineered for the Jewellery Trade</h2>
      <p class="mt-2 text-3xl font-bold tracking-tight text-zinc-950 sm:text-4xl">Everything required to run modern jewellery operations</p>
      <p class="mt-3 text-sm sm:text-base text-zinc-600">From raw bullion melting to customer retail counters, AnnexPrime handles the exact math of purity, wastage, and wages.</p>
     </div>

     <div class="grid gap-6 md:grid-cols-2 lg:grid-cols-3">
      <!-- Feature 1: Purity Touch Engine -->
      <div class="rounded-xl border border-zinc-200 bg-white p-6 shadow-xs hover:shadow-md transition">
       <div class="grid size-12 place-items-center rounded-lg bg-amber-100 text-amber-900 mb-5">
        <Gem class="size-6" />
       </div>
       <h3 class="text-lg font-semibold text-zinc-900">Touch & Wastage Precision</h3>
       <p class="mt-2 text-sm text-zinc-600 leading-relaxed">
        Automatic calculation of fine gold/silver down to 0.001 grams. Stock lines track touches (e.g. 75.00%, 83.50%, 91.60%) with custom wastage basis points (bps) for accurate ledger balances.
       </p>
       <div class="mt-4 rounded-md bg-zinc-50 p-2.5 font-mono text-xs text-zinc-700 border border-zinc-200/80">
        10.500g @ 91.60% touch = <strong class="text-zinc-950">9.618g Fine</strong>
       </div>
      </div>

      <!-- Feature 2: AnnexPrime Printing -->
      <div class="rounded-xl border border-zinc-200 bg-white p-6 shadow-xs hover:shadow-md transition">
       <div class="grid size-12 place-items-center rounded-lg bg-zinc-900 text-white mb-5">
        <Printer class="size-6" />
       </div>
       <h3 class="text-lg font-semibold text-zinc-900">AnnexPrime Printing Desktop App</h3>
       <p class="mt-2 text-sm text-zinc-600 leading-relaxed">
        High-speed background printing agent for Windows. Instant zero-dialog printing for thermal cash receipts, A4 tax invoices, worker job slips, and custom jewellery barcode tags.
       </p>
       <button type="button" class="mt-4 inline-flex items-center text-xs font-semibold text-zinc-900 hover:underline" onclick={() => setTab('downloads')}>
        Download Windows Installer <ChevronRight class="size-3.5 ml-1" />
       </button>
      </div>

      <!-- Feature 3: Scale COM Port Integration -->
      <div class="rounded-xl border border-zinc-200 bg-white p-6 shadow-xs hover:shadow-md transition">
       <div class="grid size-12 place-items-center rounded-lg bg-amber-100 text-amber-900 mb-5">
        <Scale class="size-6" />
       </div>
       <h3 class="text-lg font-semibold text-zinc-900">Live Weighing Scale Bridge</h3>
       <p class="mt-2 text-sm text-zinc-600 leading-relaxed">
        Read RS-232 serial COM port scales in real-time. Automatically parses numeric scale weights and streams live values into billing and inventory screens without manual typing.
       </p>
       <div class="mt-4 flex items-center gap-2 text-xs text-emerald-700 font-medium">
        <span class="size-2 rounded-full bg-emerald-500 animate-pulse"></span>
        <span>Real-time SSE Stream Support</span>
       </div>
      </div>

      <!-- Feature 4: Karigar Manufacturing -->
      <div class="rounded-xl border border-zinc-200 bg-white p-6 shadow-xs hover:shadow-md transition">
       <div class="grid size-12 place-items-center rounded-lg bg-zinc-900 text-white mb-5">
        <Workflow class="size-6" />
       </div>
       <h3 class="text-lg font-semibold text-zinc-900">Karigar & Process Tracking</h3>
       <p class="mt-2 text-sm text-zinc-600 leading-relaxed">
        Track each job through Wax, Casting, Stone Setting, and Polishing. Issue pure metal, log returns, calculate Karigar wages per piece or gram, and control wastage limits.
       </p>
      </div>

      <!-- Feature 5: Smart Racks & Barcode Tags -->
      <div class="rounded-xl border border-zinc-200 bg-white p-6 shadow-xs hover:shadow-md transition">
       <div class="grid size-12 place-items-center rounded-lg bg-amber-100 text-amber-900 mb-5">
        <Tag class="size-6" />
       </div>
       <h3 class="text-lg font-semibold text-zinc-900">QR Racks & Low-Stock Alerts</h3>
       <p class="mt-2 text-sm text-zinc-600 leading-relaxed">
        Print QR codes directly for warehouse trays and display racks. Scan trays using any smartphone camera to verify contents, transfer stock, and trigger minimum stock alerts.
       </p>
      </div>

      <!-- Feature 6: Cryptographic M-Pin & Device Keys -->
      <div class="rounded-xl border border-zinc-200 bg-white p-6 shadow-xs hover:shadow-md transition">
       <div class="grid size-12 place-items-center rounded-lg bg-zinc-900 text-white mb-5">
        <ShieldCheck class="size-6" />
       </div>
       <h3 class="text-lg font-semibold text-zinc-900">ECDSA P-256 Device Keys</h3>
       <p class="mt-2 text-sm text-zinc-600 leading-relaxed">
        Non-exportable browser cryptographic keypairs stored in IndexedDB. Staff log in with quick 6-digit M-Pins cryptographically tied to that physical device, preventing password leaks.
       </p>
      </div>
     </div>
    </div>
   </section>

   <!-- Call to Action Banner -->
   <section class="py-16 bg-black text-white">
    <div class="mx-auto max-w-5xl px-4 text-center sm:px-6 lg:px-8">
     <h2 class="text-3xl font-bold tracking-tight sm:text-4xl">Ready to modernize your jewellery business?</h2>
     <p class="mx-auto mt-4 max-w-2xl text-zinc-400 text-sm sm:text-base">
      Get started in minutes with our full-featured multi-company ERP. No complicated servers required.
     </p>
     <div class="mt-8 flex flex-wrap items-center justify-center gap-4">
      {#if user}
       <Button href="/" size="lg" class="bg-white hover:bg-zinc-100 text-black font-semibold h-12 px-8">
        Go to Your Dashboard
       </Button>
      {:else}
       <Button href="/register" size="lg" class="bg-white hover:bg-zinc-100 text-black font-semibold h-12 px-8">
        Start Free 14-Day Trial
       </Button>
       <Button href="/login" variant="outline" size="lg" class="border-zinc-700 text-white hover:bg-zinc-900 h-12 px-8">
        Sign in with Password or M-Pin
       </Button>
      {/if}
     </div>
    </div>
   </section>

   <!-- Interactive FAQ Section -->
   <section class="py-20 bg-white">
    <div class="mx-auto max-w-4xl px-4 sm:px-6 lg:px-8">
     <div class="text-center mb-12">
      <h2 class="text-xs font-bold uppercase tracking-wider text-amber-700">Got Questions?</h2>
      <p class="mt-2 text-3xl font-bold tracking-tight text-zinc-950">Frequently Asked Questions</p>
     </div>

     <div class="space-y-3">
      {#each faqs as faq, i}
       <div class="rounded-lg border border-zinc-200 overflow-hidden">
        <button type="button" class="w-full flex items-center justify-between p-4 text-left font-semibold text-zinc-900 hover:bg-zinc-50 transition" onclick={() => toggleFaq(i)}>
         <span>{faq.q}</span>
         <ChevronDown class={['size-4 text-zinc-500 transition-transform duration-200', openFaq === i ? 'rotate-180' : '']} />
        </button>
        {#if openFaq === i}
         <div class="p-4 pt-0 text-sm text-zinc-600 bg-zinc-50/50 leading-relaxed border-t border-zinc-100">
          {faq.a}
         </div>
        {/if}
       </div>
      {/each}
     </div>
    </div>
   </section>
  </main>
 {/if}

 <!-- TAB 2: PLANS & PRICING -->
 {#if activeTab === 'plans'}
  <main class="py-16 sm:py-24 bg-zinc-50/60">
   <div class="mx-auto max-w-7xl px-4 sm:px-6 lg:px-8">
    <div class="text-center max-w-3xl mx-auto mb-12">
     <h1 class="text-3xl sm:text-5xl font-extrabold tracking-tight text-zinc-950">Transparent plans for every jewellery enterprise</h1>
     <p class="mt-4 text-base sm:text-lg text-zinc-600">Choose the plan tailored to your business volume. All plans include automated daily backups, multi-metal support, and GST compliance.</p>

     <!-- Monthly / Annual Toggle -->
     <div class="mt-8 inline-flex items-center gap-3 rounded-full border border-zinc-200 bg-white p-1 shadow-xs">
      <button type="button" class={['rounded-full px-4 py-1.5 text-xs sm:text-sm font-semibold transition', !billingAnnual ? 'bg-black text-white shadow-xs' : 'text-zinc-600 hover:text-black']} onclick={() => billingAnnual = false}>
       Monthly Billing
      </button>
      <button type="button" class={['rounded-full px-4 py-1.5 text-xs sm:text-sm font-semibold transition flex items-center gap-1.5', billingAnnual ? 'bg-black text-white shadow-xs' : 'text-zinc-600 hover:text-black']} onclick={() => billingAnnual = true}>
       <span>Annual Billing</span>
       <span class="rounded-full bg-emerald-100 px-2 py-0.5 text-[10px] font-bold text-emerald-800">Save 20%</span>
      </button>
     </div>
    </div>

    <!-- Pricing Cards Grid -->
    <div class="grid gap-8 lg:grid-cols-3 items-stretch">
     {#each plans as p}
      <div class={['rounded-2xl border p-8 flex flex-col justify-between transition relative', p.popular ? 'border-amber-400 bg-white shadow-lg ring-1 ring-amber-400' : 'border-zinc-200 bg-white shadow-xs hover:shadow-md']}>
       {#if p.popular}
        <div class="absolute -top-3 left-1/2 -translate-x-1/2 rounded-full bg-amber-500 px-3.5 py-0.5 text-xs font-bold text-white uppercase tracking-wider shadow-xs">
         Most Popular
        </div>
       {/if}

       <div>
        <div class="flex items-center justify-between gap-2">
         <h3 class="text-xl font-bold text-zinc-950">{p.name}</h3>
         <span class="rounded bg-zinc-100 px-2 py-0.5 text-xs font-medium text-zinc-700">{p.badge}</span>
        </div>
        <p class="mt-2 text-xs sm:text-sm text-zinc-500 min-h-10 leading-relaxed">{p.desc}</p>

        <div class="mt-6 flex items-baseline gap-1">
         <span class="text-4xl font-extrabold tracking-tight text-zinc-950">
          ₹{billingAnnual ? p.annualPrice.toLocaleString('en-IN') : p.monthlyPrice.toLocaleString('en-IN')}
         </span>
         <span class="text-xs font-semibold text-zinc-500">/ month</span>
        </div>
        {#if billingAnnual}
         <p class="text-[11px] text-emerald-600 font-medium mt-1">Billed annually (₹{(p.annualPrice * 12).toLocaleString('en-IN')}/year)</p>
        {:else}
         <p class="text-[11px] text-zinc-500 font-medium mt-1">Billed monthly</p>
        {/if}

        <hr class="my-6 border-zinc-100" />

        <div class="text-xs font-bold uppercase tracking-wider text-zinc-900 mb-3">Included Capabilities:</div>
        <ul class="space-y-2.5 text-xs sm:text-sm text-zinc-700">
         {#each p.features as f}
          <li class="flex items-start gap-2.5">
           <Check class="size-4 text-emerald-600 shrink-0 mt-0.5" />
           <span>{f}</span>
          </li>
         {/each}
        </ul>
       </div>

       <div class="mt-8 pt-4">
        <Button href={user ? '/settings?tab=business' : '/register'} size="lg" class={['w-full font-semibold', p.popular ? 'bg-amber-600 hover:bg-amber-700 text-white shadow-xs' : 'bg-black hover:bg-zinc-800 text-white']}>
         {p.cta}
        </Button>
       </div>
      </div>
     {/each}
    </div>

    <!-- Security & Guarantee Footer -->
    <div class="mt-12 rounded-xl border border-zinc-200 bg-white p-6 text-center text-sm text-zinc-600">
     <div class="flex flex-wrap items-center justify-center gap-6">
      <div class="flex items-center gap-2">
       <ShieldCheck class="size-5 text-emerald-600" />
       <span>Bank-grade 256-bit data encryption</span>
      </div>
      <div class="flex items-center gap-2">
       <Database class="size-5 text-amber-600" />
       <span>Automated daily off-site cloud backups</span>
      </div>
      <div class="flex items-center gap-2">
       <CheckCircle2 class="size-5 text-zinc-900" />
       <span>Cancel or switch plans anytime</span>
      </div>
     </div>
    </div>
   </div>
  </main>
 {/if}

 <!-- TAB 3: DOWNLOAD PRODUCT (ANNEXPRIME PRINTING APPLICATION) -->
 {#if activeTab === 'downloads'}
  <main class="py-16 sm:py-24 bg-white">
   <div class="mx-auto max-w-7xl px-4 sm:px-6 lg:px-8">
    <div class="text-center max-w-3xl mx-auto mb-16">
     <div class="inline-flex items-center gap-2 rounded-full border border-zinc-200 bg-zinc-50 px-3 py-1 text-xs font-semibold text-zinc-800 mb-4">
      <Laptop class="size-3.5 text-zinc-600" />
      <span>Official Hardware Companion Suite</span>
     </div>
     <h1 class="text-3xl sm:text-5xl font-extrabold tracking-tight text-zinc-950">AnnexPrime Printing Application</h1>
     <p class="mt-4 text-base sm:text-lg text-zinc-600">
      The desktop agent connecting your jewellery store printers and digital weighing scales directly to AnnexPrime Cloud. Sub-second zero-dialog thermal printing, direct jewellery tag generation, and real-time RS-232 serial COM port bridge.
     </p>
    </div>

    <!-- Featured Download Card -->
    <div class="mx-auto max-w-4xl rounded-2xl border-2 border-zinc-900 bg-zinc-950 text-white p-8 sm:p-10 shadow-xl mb-16 relative overflow-hidden">
     <div class="pointer-events-none absolute -right-20 -bottom-20 h-64 w-64 rounded-full bg-amber-500/10 blur-3xl"></div>

     <div class="grid gap-8 md:grid-cols-5 items-center">
      <div class="md:col-span-3 space-y-4">
       <div class="inline-flex items-center gap-2 rounded bg-amber-400/20 px-2.5 py-1 text-xs font-bold text-amber-300">
        <Zap class="size-3.5" />
        LATEST RELEASE • v2.4.0 (Windows 64-bit)
       </div>
       <h2 class="text-2xl sm:text-3xl font-bold tracking-tight">AnnexPrime Printing for Windows</h2>
       <p class="text-sm text-zinc-300 leading-relaxed">
        Installs as a silent background Windows service and system tray utility. Auto-detects installed thermal and barcode printers, manages COM port weighing scales, and pairs securely using high-entropy printer tokens (<code class="text-amber-300 font-mono">apt_...</code>).
       </p>

       <div class="grid grid-cols-2 gap-3 text-xs text-zinc-400 pt-2">
        <div><strong>Supported OS:</strong> Windows 10, 11 (64-bit)</div>
        <div><strong>File Size:</strong> ~48.2 MB</div>
        <div><strong>Printers:</strong> TSC, Zebra, EPSON, TVS, Argox</div>
        <div><strong>Scales:</strong> RS-232 / USB Virtual COM</div>
       </div>
      </div>

      <div class="md:col-span-2 flex flex-col gap-3 justify-center items-stretch bg-zinc-900/80 p-5 rounded-xl border border-zinc-800">
       <Button size="lg" class="bg-amber-400 hover:bg-amber-500 text-zinc-950 font-bold h-12 shadow-sm text-sm" onclick={() => triggerDownload('windows')}>
        <Download class="size-4 mr-2" />
        Download Windows (.exe)
       </Button>
       <p class="text-center text-[11px] text-zinc-400">SHA-256 Verified Installer • Fast Setup</p>

       <div class="mt-2 pt-2 border-t border-zinc-800 text-center">
        <span class="text-xs text-zinc-400">Other operating systems:</span>
        <div class="mt-1 flex justify-center gap-3 text-xs">
         <button type="button" class="text-amber-300 hover:underline" onclick={() => triggerDownload('mac')}>macOS (.dmg)</button>
         <span class="text-zinc-600">•</span>
         <button type="button" class="text-amber-300 hover:underline" onclick={() => triggerDownload('linux')}>Linux (.AppImage)</button>
        </div>
       </div>
      </div>
     </div>
    </div>

    <!-- 3-Step Setup Instructions -->
    <div class="mx-auto max-w-4xl mb-16">
     <h2 class="text-xl font-bold text-zinc-900 text-center mb-8">How to set up AnnexPrime Printing in 3 minutes</h2>
     <div class="grid gap-6 sm:grid-cols-3">
      <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-5">
       <div class="grid size-8 place-items-center rounded-full bg-black text-white font-bold text-sm mb-3">1</div>
       <h3 class="font-semibold text-zinc-900 text-sm">Install Application</h3>
       <p class="mt-1 text-xs text-zinc-600 leading-relaxed">
        Download and run the installer on the computer attached to your thermal printer and digital scale.
       </p>
      </div>

      <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-5">
       <div class="grid size-8 place-items-center rounded-full bg-black text-white font-bold text-sm mb-3">2</div>
       <h3 class="font-semibold text-zinc-900 text-sm">Sign in with Account</h3>
       <p class="mt-1 text-xs text-zinc-600 leading-relaxed">
        Enter your AnnexPrime company URL and sign in with Owner or Manager credentials to pair the device securely.
       </p>
      </div>

      <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-5">
       <div class="grid size-8 place-items-center rounded-full bg-black text-white font-bold text-sm mb-3">3</div>
       <h3 class="font-semibold text-zinc-900 text-sm">Select Printer & COM Port</h3>
       <p class="mt-1 text-xs text-zinc-600 leading-relaxed">
        Under Settings → Printing & I/O Devices, set your default receipt printer and choose your scale's COM port for live streaming.
       </p>
      </div>
     </div>
    </div>

    <!-- More Products: Mobile Scanner App -->
    <div class="mx-auto max-w-4xl rounded-xl border border-zinc-200 bg-zinc-50 p-6 sm:p-8">
     <div class="flex flex-wrap items-center justify-between gap-4">
      <div class="flex items-center gap-4">
       <div class="grid size-12 place-items-center rounded-lg bg-zinc-900 text-white shrink-0">
        <Smartphone class="size-6" />
       </div>
       <div>
        <h3 class="text-lg font-bold text-zinc-900">AnnexPrime Mobile Scanner App</h3>
        <p class="text-xs sm:text-sm text-zinc-600">Turn any smartphone into a wireless barcode & QR warehouse scanner for rack audits and stock verification.</p>
       </div>
      </div>
      <div class="flex items-center gap-2">
       <Button variant="outline" size="sm" class="font-medium bg-white" href="/scanner">
        Open Web Scanner
       </Button>
      </div>
     </div>
    </div>
   </div>
  </main>
 {/if}

 <!-- TAB 4: PRIVACY POLICY -->
 {#if activeTab === 'privacy'}
  <main class="py-16 bg-zinc-50">
   <div class="mx-auto max-w-4xl px-4 sm:px-6 lg:px-8">
    <div class="rounded-2xl border border-zinc-200 bg-white p-8 sm:p-12 shadow-xs space-y-8">
     <div>
      <div class="inline-flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-amber-700 mb-2">
       <Lock class="size-3.5" />
       Security & Trust
      </div>
      <h1 class="text-3xl font-extrabold tracking-tight text-zinc-950 sm:text-4xl">Privacy Policy</h1>
      <p class="mt-2 text-xs text-zinc-500">Effective Date: November 16, 2026 • AnnexPrime Enterprise Platform</p>
     </div>

     <hr class="border-zinc-200" />

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">1. Commitment to Privacy</h2>
      <p>
       At AnnexPrime ("we", "our", or "the Platform"), we recognize that jewellery, bullion, and retail manufacturing businesses handle extraordinarily sensitive commercial data, including milligram gold balances, customer credit registers, GST transactions, and worker wages. We are deeply committed to protecting your business data and maintaining complete transparency.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">2. Information We Collect</h2>
      <ul class="list-disc pl-5 space-y-1 text-zinc-600">
       <li><strong>Account & Registration Details:</strong> Business name, company slug, authorized email addresses, hashed passwords, contact phone numbers, GSTIN, PAN, and business address.</li>
       <li><strong>Operational Trade Records:</strong> Inventory stock lines, purity touch rates, invoices, customer purchase records, vendor payment slips, worker job slips, and custom category tags entered by your organization.</li>
       <li><strong>Device & Hardware Pairing Telemetry:</strong> Anonymized computer names, local IP addresses, operating system versions, and printer names paired via the AnnexPrime Printing desktop tool strictly for routing print jobs.</li>
       <li><strong>Cryptographic Verification Keys:</strong> Public halves of ECDSA P-256 device key pairs. Private keys reside solely inside your browser's IndexedDB and are never transmitted to our servers.</li>
      </ul>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">3. Non-Exportable Device Cryptography</h2>
      <p>
       AnnexPrime implements client-side asymmetric cryptography (ECDSA P-256 via WebCrypto API). When you configure M-Pins for fast counter switching, the private signing key is stored in your local browser’s IndexedDB with <code class="bg-zinc-100 px-1.5 py-0.5 rounded font-mono text-xs">extractable: false</code>. It cannot be copied by scripts, extensions, or server requests. In the event of a browser reset, the key is wiped permanently, requiring password re-authentication.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">4. Multi-Tenant Data Isolation</h2>
      <p>
       Every customer company operates under strict tenant-level isolation. Database queries strictly partition data using tenant identifiers (<code class="bg-zinc-100 px-1.5 py-0.5 rounded font-mono text-xs">tid</code>). No user or employee from one company can ever access, search, or aggregate records belonging to another company.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">5. 100% Data Ownership & Export Rights</h2>
      <p>
       You retain complete and unconditional ownership of all your data. You may download complete database backups (.zip), activity logs (.csv), customer statements, and invoice records at any time. We will never sell, monetize, or disclose your proprietary trade records to third parties or advertising networks.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">6. Contact Data Privacy Officer</h2>
      <p>
       For privacy inquiries, audit requests, or account deletion commands, please contact our support desk directly via Customer Care (/care) or email <span class="font-mono text-zinc-900">privacy@annexprime.com</span>.
      </p>
     </section>
    </div>
   </div>
  </main>
 {/if}

 <!-- TAB 5: TERMS OF SERVICE -->
 {#if activeTab === 'terms'}
  <main class="py-16 bg-zinc-50">
   <div class="mx-auto max-w-4xl px-4 sm:px-6 lg:px-8">
    <div class="rounded-2xl border border-zinc-200 bg-white p-8 sm:p-12 shadow-xs space-y-8">
     <div>
      <div class="inline-flex items-center gap-1.5 text-xs font-semibold uppercase tracking-wider text-amber-700 mb-2">
       <FileText class="size-3.5" />
       Legal Agreement
      </div>
      <h1 class="text-3xl font-extrabold tracking-tight text-zinc-950 sm:text-4xl">Terms of Service</h1>
      <p class="mt-2 text-xs text-zinc-500">Last Revised: November 16, 2026 • AnnexPrime Enterprise Platform</p>
     </div>

     <hr class="border-zinc-200" />

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">1. Acceptance of Terms</h2>
      <p>
       By accessing, signing in, registering an account, or downloading the AnnexPrime Printing application, you agree to be bound by these Terms of Service. If you are entering into this agreement on behalf of a business entity (e.g. a jewellery showroom or partnership firm), you represent that you possess the full legal authority to bind that entity.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">2. Permitted Use & Multi-Firm Accounts</h2>
      <p>
       An account registered by a company Owner may operate up to five distinct company firms under one login, subject to plan limits. Each firm maintains its own books, GSTIN, and accounting ledgers. You agree not to misuse the platform, reverse-engineer proprietary algorithms, or permit unauthorized third parties to access employee credentials.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">3. Hardware & Weighing Scale Integrations</h2>
      <p>
       The AnnexPrime Printing desktop tool is provided to facilitate connectivity with local thermal receipt printers, tag printers, and RS-232 serial weighing scales. While AnnexPrime is engineered to process weights to the milligram (0.001g), you are solely responsible for ensuring your physical weighing scales are calibrated in accordance with local Legal Metrology requirements and Weights & Measures legislation.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">4. Subscription Billing, Upgrades & Cancellations</h2>
      <p>
       Subscriptions are billed on a recurring monthly or annual basis depending on your selection. You may upgrade or cancel your subscription at any time via Settings → Business. In the event of subscription cancellation, you retain the ability to export all database backups and customer records for a grace period of 30 days prior to archival.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">5. Service Availability & Backups</h2>
      <p>
       AnnexPrime conducts automated daily off-site backups of your entire company database. We strive for 99.9% application uptime. However, we shall not be held liable for temporary interruptions caused by third-party internet service providers, local electrical hardware failures, or network disconnections at the user’s physical premises.
      </p>
     </section>

     <section class="space-y-3 text-sm text-zinc-700 leading-relaxed">
      <h2 class="text-base font-bold text-zinc-900">6. Governing Law & Jurisdiction</h2>
      <p>
       These terms shall be governed by and construed in accordance with the laws of India. Any legal dispute or proceeding arising out of or related to AnnexPrime services shall be subject to the exclusive jurisdiction of the competent courts of Ahmedabad, Gujarat, India.
      </p>
     </section>
    </div>
   </div>
  </main>
 {/if}

 <!-- Footer -->
 <footer class="border-t border-zinc-200 bg-white py-12 text-zinc-600">
  <div class="mx-auto max-w-7xl px-4 sm:px-6 lg:px-8">
   <div class="grid gap-8 sm:grid-cols-2 lg:grid-cols-5">
    <!-- Col 1: Brand Info -->
    <div class="lg:col-span-2 space-y-4">
     <div class="flex items-center gap-2.5">
      <img src="/brand.svg" alt="" class="size-7" />
      <span class="text-lg font-bold text-zinc-950">AnnexPrime</span>
     </div>
     <p class="text-xs text-zinc-500 max-w-sm leading-relaxed">
      Complete Jewellery & Precious Metals ERP. Purity touch calculations, milligram-level inventory, Karigar manufacturing, instant thermal printing, and cryptographic device security.
     </p>
     <div class="text-xs text-zinc-400">
      © {new Date().getFullYear()} AnnexPrime. All rights reserved.
     </div>
    </div>

    <!-- Col 2: Solutions -->
    <div>
     <h4 class="text-xs font-bold uppercase tracking-wider text-zinc-900 mb-3">Solutions</h4>
     <ul class="space-y-2 text-xs">
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('overview')}>Retail Jewellery Billing</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('overview')}>Bullion Fine & Metal Stock</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('overview')}>Karigar Work Tracking</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('overview')}>Smart QR Racks & Storage</button></li>
     </ul>
    </div>

    <!-- Col 3: Downloads & Apps -->
    <div>
     <h4 class="text-xs font-bold uppercase tracking-wider text-zinc-900 mb-3">Downloads</h4>
     <ul class="space-y-2 text-xs">
      <li><button type="button" class="hover:text-black transition font-semibold text-zinc-900 flex items-center gap-1" onclick={() => setTab('downloads')}><Printer class="size-3" />AnnexPrime Printing App</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => triggerDownload('windows')}>Windows Installer (.exe)</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => triggerDownload('mac')}>macOS Companion (.dmg)</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => triggerDownload('linux')}>Linux AppImage</button></li>
     </ul>
    </div>

    <!-- Col 4: Platform & Legal -->
    <div>
     <h4 class="text-xs font-bold uppercase tracking-wider text-zinc-900 mb-3">Platform & Legal</h4>
     <ul class="space-y-2 text-xs">
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('plans')}>Subscription Plans</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('privacy')}>Privacy Policy</button></li>
      <li><button type="button" class="hover:text-black transition" onclick={() => setTab('terms')}>Terms of Service</button></li>
      <li><a href="/login" class="hover:text-black transition">Sign In to Workspace</a></li>
     </ul>
    </div>
   </div>
  </div>
 </footer>
</div>
