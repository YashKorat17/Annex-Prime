<script lang="ts">
 import type { Snippet } from 'svelte';
 import type { HTMLAttributes } from 'svelte/elements';
 import * as Card from '$lib/components/ui/card';
 import { cn } from '$lib/utils';
 // One card of a Settings page: shadcn's Card laid out for settings. danger marks a card whose action cannot be undone.
 // Every Settings tab and the cards it borrows (payments, printing devices and routes) use it.
 let {danger=false,class:className='',children,...rest}:HTMLAttributes<HTMLDivElement>&{danger?:boolean;children:Snippet}=$props();
</script>

<Card.Root class={cn('grid min-w-0 gap-4 p-4 sm:p-5',danger&&'ring-destructive/40',className)} {...rest}>{@render children()}</Card.Root>
