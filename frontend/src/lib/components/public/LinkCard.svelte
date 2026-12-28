<script module lang="ts">
 // One watcher for every card on the page.
 let watch:IntersectionObserver|undefined;
 const come=new WeakMap<Element,()=>void>();
 const curve='cubic-bezier(0.16, 1, 0.3, 1)';
 /** Comes up into its place the first time it is seen, a moment after the one before it in its row, while its photo draws back
  * to its own size. A page that was come back to stands as it was left. */
 const rise=(late:number)=>(node:HTMLElement)=>{
  if(still()||route.back||typeof IntersectionObserver==='undefined')return;
  watch??=new IntersectionObserver(list=>{for(const e of list)if(e.isIntersecting){watch?.unobserve(e.target);come.get(e.target)?.();come.delete(e.target)}},{rootMargin:'0px 0px -4% 0px'});
  node.style.opacity='0';
  come.set(node,()=>{
   node.style.opacity='';
   node.animate([{opacity:0,transform:'translateY(3rem) scale(0.95)'},{opacity:1,transform:'none'}],{duration:950,delay:late*80,easing:curve,fill:'backwards'});
   node.querySelector('img')?.animate([{transform:'scale(1.18)'},{transform:'none'}],{duration:1500,delay:late*80,easing:curve,fill:'backwards'});
  });
  watch.observe(node);
  return()=>{watch?.unobserve(node);come.delete(node)};
 };
</script>
<script lang="ts">
 import { untrack } from 'svelte';
 import { codeOf, still, toItem, type LinkItem } from '$lib/linkpage';
 import { route } from '$lib/router.svelte';
 import LinkPhoto from './LinkPhoto.svelte';
 // One product or design among the others. Opened, its photo grows into the product's own page (Catalog.svelte move finds it by data-photo, and lit hides it here while it travels).
 let {x,look,fill,photo,lit,late}:{x:LinkItem;look:'cards'|'list'|'photos'|'table';fill:boolean;photo:(id:string,small?:boolean)=>string;lit:boolean;late:number}=$props();
 let code=$derived(codeOf(x));let beside=$derived(look==='list'||look==='table');
 // The few details people choose by; the rest is on its page. One of many lines says its first and how many follow.
 let facts=$derived(look==='photos'?[]:x.facts.filter(f=>f[0]!=='Code'&&f[0]!=='Category').slice(0,look==='cards'?3:look==='list'?4:2));
 const short=(v:string)=>{const rows=v.split('\n');return rows.length>1?`${rows[0]} +${rows.length-1}`:v};
 // A photo that fills its square may lose its edges; a drawing of a CAD file is always shown whole.
 let whole=$derived(!fill||!!x.photos[0]?.startsWith('file-'));
</script>

<!-- The tile's one row is as tall as the tile: a tall photo made it taller, and showed its top half instead of its middle. -->
<a href={toItem(x.id)} class={['lk-press group block rounded-[1.125rem] outline-none focus-visible:ring-3 focus-visible:ring-ring/50',beside&&'grid grid-cols-[6.5rem_minmax(0,1fr)] items-center gap-4 bg-muted/60 p-3 transition-colors hover:bg-muted sm:grid-cols-[8.5rem_minmax(0,1fr)]']} {@attach rise(untrack(()=>late))} translate="no">
 <span class={['lk-tile grid aspect-square grid-rows-[minmax(0,1fr)] place-items-center overflow-hidden bg-muted',beside?'rounded-xl':'rounded-[1.125rem]']} data-photo={x.id}>
  <LinkPhoto src={x.photos.length?photo(x.photos[0],true):''} title={x.title} words="text-4xl sm:text-5xl" class={['transition-[scale] duration-700 ease-(--out) group-hover:scale-105',whole?'object-contain':'object-cover',lit&&'invisible']}/>
 </span>
 <span class={['grid min-w-0 content-start gap-0.5',!beside&&'px-1 pt-3.5 pb-1']}>
  <span class="text-base leading-snug font-semibold tracking-[-0.01em] break-words sm:text-[1.0625rem]">{x.title}</span>
  {#if code}<span class="text-sm text-muted-foreground tabular-nums">{code}</span>{/if}
  {#each facts as [label,value],i (i)}<span class="flex min-w-0 flex-wrap gap-x-1.5 text-[0.8125rem] sm:text-sm"><span class="text-muted-foreground" translate="yes">{label}</span><span class="min-w-0 break-words tabular-nums">{short(value)}</span></span>{/each}
 </span>
</a>
