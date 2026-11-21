<script lang="ts">
 import { onMount } from 'svelte';
 import { Copy, Download, Upload, Trash2, X, Plus } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { deleteDownload, megabytes, siteDownloads, uploadDownload, type SiteDownload } from '$lib/sitedata';
 import { rootLocked } from '$lib/root';
 import { go } from '$lib/router.svelte';
 // AnnexOne Desktop for Windows: the installers this server holds (GET /api/public/downloads, DOWNLOAD_DIR), the newest
 // first, each with its size and SHA-256 to check the file, and how to set it up. root: the server's root account, able
 // to upload a new version or delete one.
 let { root = false }: { root?: boolean } = $props();
 let list = $state<SiteDownload[] | null>(null);
 let error = $state('');
 let showUpload = $state(false);
 let uploadFile = $state<File | null>(null);
 let uploadVersion = $state('');
 let uploading = $state(false);
 let uploadProgress = $state(0);

 function load() { error = ''; siteDownloads().then(d => list = d).catch(e => error = (e as Error).message); }
 onMount(load);
 let latest = $derived(list?.[0]);
 let earlier = $derived(list?.slice(1) ?? []);
 const day = (iso: string) => new Date(iso).toLocaleDateString('en-IN', { day: 'numeric', month: 'short', year: 'numeric' });
 const server = location.host;
 async function copy(text: string, what: string) { try { await navigator.clipboard.writeText(text); toast.success(`${what} copied`); } catch { toast.error('Copying is blocked in this browser; select the text instead'); } }

 function onFileSelected(e: Event) {
  const target = e.currentTarget as HTMLInputElement;
  const file = target.files?.[0];
  if (!file) return;
  uploadFile = file;
  const match = file.name.match(/(\d+\.\d+\.\d+)/);
  if (match) uploadVersion = match[0];
 }

 async function handleUpload(e: SubmitEvent) {
  e.preventDefault();
  if (!uploadFile) { toast.error('Choose an installer file (.msi or .exe)'); return; }
  uploading = true;
  uploadProgress = 0;
  try {
   const res = await uploadDownload(uploadFile, uploadVersion, p => uploadProgress = p);
   toast.success(`AnnexOne Desktop ${res.version} uploaded successfully`);
   showUpload = false;
   uploadFile = null;
   uploadVersion = '';
   load();
  } catch (err) {
   failed(err);
  } finally {
   uploading = false;
   uploadProgress = 0;
  }
 }

 async function remove(file: string) {
  if (!confirm(`Are you sure you want to remove ${file}?`)) return;
  try {
   await deleteDownload(file);
   toast.success(`Removed ${file}`);
   load();
  } catch (err) {
   failed(err);
  }
 }
 // Installers change only through the root console: locked (428), it asks for the password there first.
 function failed(err: unknown) {
  if (rootLocked(err)) toast.error('Open the root console and confirm your password first, then try again', { action: { label: 'Root console', onClick: () => go('/root') } });
  else toast.error((err as Error).message);
 }

 const steps: [string, string][] = [
  ['Install it', 'Run the .msi on the Windows PC your printers and weighing scale are plugged into. Closing its window leaves it running in the tray, so jobs keep printing.'],
  ['Connect it', `Open AnnexOne Desktop: AnnexOne opens in its window. If this server is not one.anxme.in, set ${server} under the app’s Settings → General → Server. Then sign the PC in for printing once, in Settings → Connection, as the owner, an admin or a manager; it stays signed in until it is removed.`],
  ['Choose the printers', 'In AnnexOne, open Settings → Printing & I/O Devices and pick this PC and a printer for invoices, payments, statements and labels.'],
  ['Print', 'Instant Print on a bill, statement or product now prints there at once, without a print dialog. The queue in the app shows each job.'],
 ];
</script>

<div class="grid gap-14">
 <div class="flex flex-wrap items-start justify-between gap-4">
  <div class="grid max-w-2xl gap-3">
   <h1 class="text-3xl font-semibold tracking-tight sm:text-4xl">AnnexOne Desktop</h1>
   <p class="text-muted-foreground">AnnexOne as a Windows app, for the PC beside your printers. It opens AnnexOne in its own window, prints the bills, statements and tags AnnexOne sends it straight to the right printer, and reads a weighing scale on a COM port into your forms.</p>
  </div>
  {#if root}
   <Button variant="outline" size="sm" onclick={() => showUpload = true}><Upload data-icon="inline-start"/>Upload new version</Button>
  {/if}
 </div>

 <section aria-labelledby="installer" class="grid gap-6 rounded-2xl bg-black p-6 text-white sm:p-10 lg:grid-cols-[1.3fr_1fr] lg:items-center">
  <div class="grid gap-3">
   <div class="flex items-center gap-3">
    <h2 id="installer" class="text-2xl font-semibold tracking-tight">{latest ? `${latest.app} ${latest.version}` : 'AnnexOne Desktop for Windows'}</h2>
    {#if root && latest}
     <button type="button" class="rounded p-1 text-white/50 hover:bg-white/10 hover:text-red-400" aria-label="Delete this installer" title="Delete this version" onclick={() => remove(latest.file)}><Trash2 class="size-4"/></button>
    {/if}
   </div>
   <p class="text-white/70">For Windows 10 and 11, 64-bit. The installer adds Microsoft Edge WebView2 if the PC does not have it yet.</p>
   {#if latest}<dl class="mt-2 grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 text-sm text-white/80">
    <dt class="text-white/50">File</dt><dd class="break-all">{latest.file}</dd>
    <dt class="text-white/50">Size</dt><dd class="tabular-nums">{megabytes(latest.size)}</dd>
    <dt class="text-white/50">Published</dt><dd>{day(latest.updatedAt)}</dd>
    <dt class="text-white/50">SHA-256</dt><dd class="flex min-w-0 items-start gap-2"><code class="min-w-0 break-all text-xs leading-relaxed text-white/80">{latest.sha256}</code><button type="button" class="shrink-0 rounded p-1 text-white/60 hover:bg-white/10 hover:text-white" aria-label="Copy SHA-256" onclick={()=>copy(latest.sha256,'SHA-256')}><Copy class="size-3.5"/></button></dd>
   </dl>{/if}
  </div>
  <div class="grid justify-items-start gap-3 lg:justify-items-end">
   {#if error}<p class="text-white/80">The downloads could not be loaded: {error}</p><Button variant="secondary" onclick={load}>Try again</Button>
   {:else if !list}<div class="h-12 w-56 animate-pulse rounded-md bg-white/10" aria-label="Loading downloads"></div>
   {:else if latest}
    <div class="flex flex-wrap items-center gap-2">
     <Button href={latest.url} download={latest.file} size="lg" class="h-12 bg-[#e6c56c] px-6 text-base text-black hover:bg-[#d9b55a]"><Download data-icon="inline-start"/>Download the .{latest.kind}</Button>
     {#if root}<Button variant="outline" class="h-12 border-white/20 bg-transparent text-white hover:bg-white/10 hover:text-white" onclick={() => showUpload = true}><Upload data-icon="inline-start"/>Upload version</Button>{/if}
    </div>
    <span class="text-sm text-white/60">{megabytes(latest.size)}, Windows 64-bit</span>
   {:else if root}
    <p class="max-w-xs text-white/80">The installer is not on this server yet. Upload the AnnexOne Desktop installer (.msi or .exe) to make it available for download.</p>
    <Button size="lg" class="h-12 bg-[#e6c56c] px-6 text-base text-black hover:bg-[#d9b55a]" onclick={() => showUpload = true}><Upload data-icon="inline-start"/>Upload installer</Button>
   {:else}
    <p class="max-w-xs text-white/80">The installer is not on this server yet. Ask whoever runs your AnnexOne server.</p>
   {/if}
  </div>
 </section>

 {#if showUpload}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
   <div class="grid w-full max-w-md gap-4 rounded-xl border bg-background p-6 shadow-xl">
    <div class="flex items-center justify-between">
     <h3 class="text-lg font-semibold">Upload AnnexOne Desktop</h3>
     <button type="button" class="rounded p-1 text-muted-foreground hover:bg-muted" onclick={() => showUpload = false} aria-label="Close dialog"><X class="size-4"/></button>
    </div>
    <p class="text-sm text-muted-foreground">Upload an AnnexOne Desktop installer (.msi or .exe). It will be published for download on this server with its version and SHA-256 hash.</p>
    <form class="grid gap-4" onsubmit={handleUpload}>
     <label class="field">
      <span class="label">Installer file (.msi or .exe)</span>
      <input type="file" accept=".msi,.exe" required onchange={onFileSelected} class="block w-full text-sm file:mr-3 file:rounded-md file:border-0 file:bg-primary file:px-3 file:py-1.5 file:text-sm file:font-medium file:text-primary-foreground hover:file:opacity-90"/>
     </label>
     <label class="field">
      <span class="label">Version (e.g. 1.4.0)</span>
      <Input type="text" placeholder="1.4.0" bind:value={uploadVersion} required pattern="\d+\.\d+\.\d+"/>
     </label>
     <div class="mt-2 flex justify-end gap-2">
      <Button type="button" variant="outline" onclick={() => showUpload = false} disabled={uploading}>Cancel</Button>
      <Button type="submit" disabled={uploading || !uploadFile}>{uploading ? `Uploading ${uploadProgress > 0 ? `${uploadProgress}%` : '…'}` : 'Upload and publish'}</Button>
     </div>
    </form>
   </div>
  </div>
 {/if}

 <section aria-labelledby="setup" class="grid gap-6">
  <h2 id="setup" class="text-xl font-semibold">Set it up</h2>
  <ol class="grid gap-x-10 gap-y-8 md:grid-cols-2">
   {#each steps as [title, text], i (title)}<li class="grid grid-cols-[2rem_1fr] gap-3"><span class="grid size-8 place-items-center rounded-full border text-sm font-semibold tabular-nums" aria-hidden="true">{i + 1}</span><div class="grid gap-1"><h3 class="font-semibold">{title}</h3><p class="text-muted-foreground">{text}</p></div></li>{/each}
  </ol>
 </section>

 <section aria-labelledby="check" class="grid gap-3 border-t pt-10">
  <h2 id="check" class="text-xl font-semibold">Check the file</h2>
  <p class="max-w-2xl text-muted-foreground">Before running it, you can make sure the file is the one this server offers: in PowerShell, in the folder you saved it to, run the line below and compare the hash with the SHA-256 above.</p>
  <div class="flex max-w-2xl items-center gap-2 rounded-lg border bg-muted px-3 py-2"><code class="min-w-0 flex-1 overflow-x-auto text-sm whitespace-nowrap">Get-FileHash ".\{latest?.file ?? 'AnnexOne-Desktop.msi'}" -Algorithm SHA256</code><button type="button" class="shrink-0 rounded p-1 hover:bg-white" aria-label="Copy the command" onclick={()=>copy(`Get-FileHash ".\\${latest?.file ?? 'AnnexOne-Desktop.msi'}" -Algorithm SHA256`,'Command')}><Copy class="size-4"/></button></div>
 </section>

 {#if earlier.length}<section aria-labelledby="earlier" class="grid gap-3 border-t pt-10">
  <h2 id="earlier" class="text-xl font-semibold">Earlier versions</h2>
  <div class="overflow-x-auto rounded-xl border"><table class="w-full min-w-[32rem] text-sm"><thead class="bg-muted text-left"><tr><th class="px-4 py-2.5 font-medium">Version</th><th class="px-4 py-2.5 font-medium">Published</th><th class="px-4 py-2.5 text-right font-medium">Size</th><th class="px-4 py-2.5"><span class="sr-only">Download</span></th>{#if root}<th class="px-4 py-2.5 w-10"><span class="sr-only">Actions</span></th>{/if}</tr></thead><tbody>
   {#each earlier as d (d.file)}<tr class="border-t"><td class="px-4 py-2.5">{d.app} {d.version}</td><td class="px-4 py-2.5">{day(d.updatedAt)}</td><td class="px-4 py-2.5 text-right tabular-nums">{megabytes(d.size)}</td><td class="px-4 py-2.5 text-right"><a href={d.url} download={d.file} class="font-medium underline underline-offset-4">Download</a></td>{#if root}<td class="px-4 py-2.5 text-right"><button type="button" class="rounded p-1 text-muted-foreground hover:bg-muted hover:text-destructive" title={`Delete ${d.file}`} aria-label={`Delete ${d.file}`} onclick={() => remove(d.file)}><Trash2 class="size-3.5"/></button></td>{/if}</tr>{/each}
  </tbody></table></div>
 </section>{/if}

 <section aria-labelledby="phones" class="grid gap-3 border-t pt-10">
  <h2 id="phones" class="text-xl font-semibold">On a phone or tablet</h2>
  <p class="max-w-2xl text-muted-foreground">There is nothing to download. Open this site in Chrome or Safari and add it to the home screen: it opens full screen like an app, signs in with your M-Pin, and scans rack and product QR codes with the camera.</p>
 </section>
</div>
