<script lang="ts">
 import * as Avatar from '$lib/components/ui/avatar';
 import { cn } from '$lib/utils';
 import { logoSrc, initials } from '$lib/posts.svelte';
 // A business's picture in messages (shadcn Avatar): its logo, else its initials. dot: a green dot for unread.
 let {name,logo='',size='default',class:className='',dot=false}:{name:string;logo?:string;size?:'sm'|'default'|'lg'|'xl';class?:string;dot?:boolean}=$props();
</script>
<Avatar.Root size={size==='xl'?'lg':size} class={cn(size==='xl'&&'size-14',className)}>
 {#if logo}<Avatar.Image src={logoSrc(logo)} alt={name}/>{/if}
 <Avatar.Fallback class="text-xs font-medium" translate="no">{initials(name)}</Avatar.Fallback>
 {#if dot}<Avatar.Badge class="bg-sky-600"/>{/if}
</Avatar.Root>
