<script lang="ts">
 import { LockKeyhole } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { unlockRoot, type RootLock } from '$lib/root';
 // Root's password asked again (the API answered 428): it opens the root console, all data and the backups on this session for a while.
 let {what,onopen}:{what:string;onopen:(state:RootLock)=>void}=$props();
 let password=$state('');let busy=$state(false);
 async function unlock(e:SubmitEvent){e.preventDefault();busy=true;try{const s=await unlockRoot(password);password='';if(s.unlocked)onopen(s)}catch(err){toast.error((err as Error).message)}finally{busy=false}}
</script>

<form class="grid max-w-md gap-3 rounded-2xl border p-5" onsubmit={unlock}>
 <div class="flex items-center gap-2"><LockKeyhole class="size-5"/><h3 class="font-semibold">Confirm it is you</h3></div>
 <p class="label">{what} Enter your account's password to open it on this device for a while.</p>
 <label class="field"><span class="label">Password</span><Input type="password" bind:value={password} required maxlength={72} autocomplete="current-password"/></label>
 <Button type="submit" disabled={busy||!password}>{busy?'Checking…':'Open'}</Button>
</form>
