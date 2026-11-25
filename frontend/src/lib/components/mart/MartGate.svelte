<script lang="ts">
 import { Store } from '@lucide/svelte';
 import * as Dialog from '$lib/components/ui/dialog';
 import { Button } from '$lib/components/ui/button';
 import { gate } from '$lib/martgate.svelte';
 import { signInLink } from '$lib/mart';
 // The sign-in dialog of public AnnexMart: a visitor who likes, follows, shares, messages or saves is asked to sign in to AnnexOne
 // (or create an account there), which opens that business inside AnnexOne afterwards.
</script>
<Dialog.Root bind:open={gate.open}>
 <Dialog.Content class="sm:max-w-sm">
  <div class="grid justify-items-center gap-4 pt-2 text-center">
   <span class="grid size-14 place-items-center rounded-2xl bg-gradient-to-br from-[#f58529] via-[#dd2a7b] to-[#515bd4] text-white shadow-md"><Store class="size-7"/></span>
   <Dialog.Header class="items-center text-center"><Dialog.Title class="text-xl">Sign in to {gate.what || 'continue'}</Dialog.Title>
    <Dialog.Description>Liking, following, sharing and messaging businesses take an AnnexOne account. It is free to create one.</Dialog.Description></Dialog.Header>
   <div class="grid w-full gap-2">
    <Button size="lg" href={signInLink(gate.next)}>Log in</Button>
    <Button size="lg" variant="outline" href={signInLink(gate.next, true)}>Create an account</Button>
   </div>
   <button type="button" class="label text-sm hover:underline" onclick={() => gate.open = false}>Not now</button>
  </div>
 </Dialog.Content>
</Dialog.Root>
