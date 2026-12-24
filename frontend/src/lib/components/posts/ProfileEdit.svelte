<script lang="ts">
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { Checkbox } from '$lib/components/ui/checkbox';
 import { Input } from '$lib/components/ui/input';
 import { Textarea } from '$lib/components/ui/textarea';
 import { saveProfile } from '$lib/posts.svelte';
 // Edit profile: a bio, one link (a website or catalogue, shown under the bio) and whether the profile is private (seen only by the
 // customers and suppliers the business saved itself, not by one that merely saved it, and by the businesses it follows) or public: to every business on
 // AnnexOne. Name, picture and city are the business details in Settings → Business.
 let {bio:start,link:startLink='',private:wasPrivate,close,done}:{bio:string;link?:string;private:boolean;close:()=>void;done:(bio:string,isPrivate:boolean,link:string)=>void}=$props();
 // svelte-ignore state_referenced_locally
 let bio=$state(start);
 // svelte-ignore state_referenced_locally
 let link=$state(startLink);
 // svelte-ignore state_referenced_locally
 let closed=$state(wasPrivate);
 let busy=$state(false);
 async function save(e:SubmitEvent){e.preventDefault();busy=true;try{const r=await saveProfile(closed,bio.trim(),link.trim());toast.success(r.message);done(r.data.bio,r.data.private,r.data.link)}catch(err){toast.error((err as Error).message)}finally{busy=false}}
</script>
<Dialog.Root open onOpenChange={o=>{if(!o&&!busy)close()}}>
 <Dialog.Content class="sm:max-w-md">
  <Dialog.Header><Dialog.Title>Edit profile</Dialog.Title><Dialog.Description>Name, picture and city are your business details in Settings → Business.</Dialog.Description></Dialog.Header>
  <form class="grid gap-4" onsubmit={save}>
   <label class="grid gap-1.5"><span class="label">Bio</span><Textarea bind:value={bio} rows={3} maxlength={300} placeholder="Wholesale 22k jewellery since 1998 · Rajkot"/><span class="label justify-self-end text-xs">{bio.length} / 300</span></label>
   <label class="grid gap-1.5"><span class="label">Link (optional)</span><Input type="text" inputmode="url" maxlength={200} bind:value={link} placeholder="www.yourshop.in"/></label>
   <label class="flex items-start gap-2.5 rounded-lg border p-3"><Checkbox class="mt-1" bind:checked={closed}/><span><span class="font-medium">Private profile</span><span class="label block text-sm">Only the customers and suppliers you saved yourself and the businesses you follow see your posts, reels and stories. Others see your name and Follow; following them back opens it to them. A public profile shows to every business on AnnexOne.</span></span></label>
   <Button href="/settings?tab=business" variant="link" class="justify-self-start px-0">Change name, picture or city</Button>
   <Dialog.Footer><Button type="button" variant="ghost" disabled={busy} onclick={close}>Cancel</Button><Button type="submit" disabled={busy}>{busy?'Saving…':'Save'}</Button></Dialog.Footer>
  </form>
 </Dialog.Content>
</Dialog.Root>
