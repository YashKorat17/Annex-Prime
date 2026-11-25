<script lang="ts">
 import { MessageCircle } from '@lucide/svelte';
 import { toast } from 'svelte-sonner';
 import { Button } from '$lib/components/ui/button';
 import Avatar from './Avatar.svelte';
 import Verified from './Verified.svelte';
 import { follow, unfollow, followLabel, type BusinessCard } from '$lib/posts.svelte';
 // One business in a list (followers, following, suggestions, search): who it is, how it stands with this business, and its
 // buttons: Follow, Follow back or Following (a tap on Following unfollows), and Message.
 let {card,canFollow=true,go,remove}:{card:BusinessCard;canFollow?:boolean;go?:()=>void;remove?:()=>void}=$props();
 let busy=$state(false);
 async function toggle(){if(busy)return;busy=true;try{const r=card.following?await unfollow(card.id):await follow(card.id);card.following=r.data.following;card.followsYou=r.data.followsYou;toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{busy=false}}
 let about=$derived([card.followsYou&&!card.following?'Follows you':card.followsYou&&card.following?'You follow each other':'',card.network?'Customer or supplier':'',card.city??''].filter(Boolean).join(' · '));
</script>
<li class="flex items-center gap-3 py-2">
 <a href={card.mine?'/profile':`/profile/${card.id}`} class="flex min-w-0 flex-1 items-center gap-3" onclick={go}><Avatar name={card.name} logo={card.logo} size={44}/><span class="min-w-0"><span class="flex items-center gap-1 truncate font-medium" translate="no">{card.name}{#if card.verified}<Verified size={14}/>{/if}</span>{#if about}<span class="label block truncate text-xs" translate="no">{about}</span>{/if}</span></a>
 {#if !card.mine}
  <Button size="icon" variant="ghost" href={`/chat/${card.id}`} aria-label={`Message ${card.name}`} onclick={go}><MessageCircle/></Button>
  {#if canFollow}<Button size="sm" variant={card.following?'outline':'default'} disabled={busy} onclick={toggle}>{followLabel(card)}</Button>{/if}
  {#if remove}<Button size="sm" variant="ghost" onclick={remove}>Remove</Button>{/if}
 {/if}
</li>
