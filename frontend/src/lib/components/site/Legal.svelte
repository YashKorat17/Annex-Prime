<script lang="ts">
 // Privacy and terms, in plain words, saying only what AnnexOne actually does. page: which one.
 let { page }: { page: 'privacy' | 'terms' } = $props();
 const updated = '16 November 2026';
 const privacy: [string, string[]][] = [
  ['What is kept', [
   'Your account: name, email, a hash of your password (never the password), your role and the devices you sign in on.',
   'Your companies’ books: customers, products, stock, invoices, payments, works, expenses and the rest you enter, with the photos and files you upload.',
   'An activity log of every change, by whom and when, which owners and admins can read.',
  ]],
  ['On your devices', [
   'A session cookie keeps you signed in, and a device cookie lets AnnexOne know a device it has seen before.',
   'An M-Pin is tied to a key made in that browser that cannot be copied out of it; the server keeps only the key’s public half.',
   'Choices such as the sidebar, label sizes and print options are kept in the browser.',
  ]],
  ['Email', [
   'AnnexOne sends codes to register, reset a password or confirm a main device, and the notices you turn on, such as low stock, reminders and customer care reports. Turn notices off in Settings → Notifications.',
  ]],
  ['Who sees your data', [
   'Your team, as their roles allow. Each company’s records are kept apart from every other company’s.',
   'Another company sees an invoice only when you send it on Annex Ecosystem, and a customer sees only what a link you share shows them.',
   'The server’s root account can see accounts and plans to run the service, and alone can download or restore whole backups of the database.',
   'Nothing is sold or shown to advertisers.',
  ]],
  ['Keeping safe', [
   'Sign-ins are checked for risk; repeated wrong tries and suspicious activity block the device for a while.',
   'Backups of the database are kept on the server, and only its root account can use them.',
  ]],
  ['Deleting', [
   'The owner can delete the account from Settings. It is locked for 15 days, in case it was a mistake, and then deleted for good with its companies’ books.',
  ]],
 ];
 const terms: [string, string[]][] = [
  ['Using AnnexOne', [
   'An account belongs to its owner, who runs up to five companies on it and decides who on the team signs in and with which role.',
   'You are responsible for what you and your team enter, and for keeping passwords and M-Pins private.',
  ]],
  ['Plans', [
   'Your plan decides which parts of AnnexOne the account opens and how many team members and companies it holds. AnnexOne gives and changes plans; the Plans page lists them.',
   'When a plan ends, the account moves to the default plan, and nothing you entered is deleted.',
  ]],
  ['Your books', [
   'AnnexOne works out fine, amounts and GST from what you enter and your company’s settings. Check bills before you issue them; your filings are yours.',
   'Weights come from your scales: keep them calibrated as legal metrology requires.',
  ]],
  ['Suspension', [
   'An account that is misused can be suspended. Its data is kept, and its owner can still sign in to read why and report a problem.',
  ]],
  ['The printing app', [
   'AnnexOne Printing runs on your PC with your permission, prints what your company sends it and reads the ports you choose. Uninstall it from Windows Settings at any time.',
  ]],
  ['Questions', [
   'Signed in, report a problem from Customer care; the answer shows there and by email.',
  ]],
 ];
 let sections = $derived(page === 'privacy' ? privacy : terms);
</script>

<article class="grid gap-10">
 <header class="grid gap-2">
  <h1 class="text-3xl font-semibold tracking-tight sm:text-4xl">{page === 'privacy' ? 'Privacy' : 'Terms of use'}</h1>
  <p class="text-sm text-muted-foreground">Last updated {updated}. {page === 'privacy' ? 'How AnnexOne handles what you keep in it.' : 'The rules for using AnnexOne.'}</p>
 </header>
 {#each sections as [title, lines] (title)}<section class="grid gap-3">
  <h2 class="text-lg font-semibold">{title}</h2>
  {#if lines.length === 1}<p class="leading-relaxed text-pretty">{lines[0]}</p>
  {:else}<ul class="grid gap-2 leading-relaxed">{#each lines as l (l)}<li class="grid grid-cols-[0.75rem_1fr] gap-3"><span class="mt-[0.65em] size-1.5 rounded-full bg-black"></span><span class="text-pretty">{l}</span></li>{/each}</ul>{/if}
 </section>{/each}
 <p class="border-t pt-6 text-sm text-muted-foreground">See also <a class="font-medium text-black underline underline-offset-4" href={page === 'privacy' ? '/terms' : '/privacy'}>{page === 'privacy' ? 'Terms of use' : 'Privacy'}</a>.</p>
</article>
