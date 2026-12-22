<script lang="ts" module>
 // One series of a SeriesChart: a name for the legend and tooltip, one value per x (null where it has none), its colour slot
 // (1 blue, 2 orange, 3 aqua: the first three slots of the checked palette, safe for colour-blind readers; 0 grey, for what
 // does not count, as a price while its market is shut), and whether it is drawn dashed (expected, not yet happened) or as
 // bars from zero (errors, gains and losses; two series of bars stand side by side).
 export type Series = { name: string; values: (number|null|undefined)[]; slot?: 0|1|2|3; dashed?: boolean; bars?: boolean };
</script>

<script lang="ts">
 // A chart of one or more series over the same days on one axis: lines (solid, or dashed for what is expected), bars from
 // zero, and an optional shaded likely range. A crosshair and a tooltip with every series' value follow the pointer (touch
 // too); two or more series get a legend, so a series is never told apart by colour alone. Every chart on the AI page also
 // has a table beside it. tick formats the axis (short), format the tooltip (exact).
 let {xs,series,band,format,tick=format,dateOf=(x:string)=>x,label,height=220,zero=true}:{xs:string[];series:Series[];band?:{low:(number|null|undefined)[];high:(number|null|undefined)[]};format:(v:number)=>string;tick?:(v:number)=>string;dateOf?:(x:string)=>string;label:string;height?:number;zero?:boolean}=$props();
 let width=$state(640);
 const pad={l:78,r:10,t:10,b:24};
 const num=(v:unknown):v is number=>typeof v==='number'&&Number.isFinite(v);
 let vals=$derived([...series.flatMap(s=>s.values.filter(num)),...(band?[...band.low.filter(num),...band.high.filter(num)]:[])]);
 // Bars and errors go below zero; prices never start at zero (zero=false), so their moves show.
 let lo=$derived.by(()=>{const m=Math.min(...vals);return zero||series.some(s=>s.bars)?Math.min(0,m):m});
 let hi=$derived.by(()=>{const m=Math.max(...vals);const l=lo;return m>l?m+(m-l)*0.05:l+1});
 let w=$derived(Math.max(width-pad.l-pad.r,10));let h=$derived(height-pad.t-pad.b);
 let n=$derived(xs.length);
 // A chart with bars gives each x a band of its own, so its first and last bars stay inside; lines run from edge to edge.
 let bars=$derived(series.filter(s=>s.bars));
 const xAt=(i:number)=>bars.length?pad.l+(i+0.5)*w/Math.max(n,1):pad.l+(n<2?w/2:i*w/(n-1));
 const yAt=(v:number)=>pad.t+h-(v-lo)/(hi-lo)*h;
 // A line breaks where its series has no value, so a gap in the data is never drawn as a straight run.
 const path=(v:(number|null|undefined)[])=>{let d='',up=false;v.forEach((y,i)=>{if(!num(y)){up=false;return}d+=`${up?'L':'M'}${xAt(i).toFixed(1)},${yAt(y).toFixed(1)}`;up=true});return d};
 let shade=$derived.by(()=>{if(!band)return '';const idx=xs.map((_,i)=>num(band.low[i])&&num(band.high[i])?i:-1).filter(i=>i>=0);if(idx.length<2)return '';
  return `M${idx.map(i=>`${xAt(i).toFixed(1)},${yAt(band.high[i]!).toFixed(1)}`).join('L')}L${idx.slice().reverse().map(i=>`${xAt(i).toFixed(1)},${yAt(band.low[i]!).toFixed(1)}`).join('L')}Z`});
 let ticks=$derived([lo,(lo+hi)/2,hi]);
 // The bars of one x share its band.
 let barW=$derived(Math.max(1.5,Math.min(14*Math.max(bars.length,1),w/Math.max(n,1)-2)/Math.max(bars.length,1)));
 const barX=(s:Series,i:number)=>xAt(i)+barW*(bars.indexOf(s)-bars.length/2);
 // Few wide bands are all labelled. Else a narrow chart (a phone) labels only its ends, so long labels never run into each
 // other.
 let each=$derived(bars.length>0&&w/Math.max(n,1)>=64);
 let xTicks=$derived(n?each?xs.map((_,i)=>i):[...new Set(width<520?[0,n-1]:[0,Math.floor((n-1)/2),n-1])]:[]);
 let at=$state(-1);
 function move(e:PointerEvent){const r=(e.currentTarget as SVGElement).getBoundingClientRect();const x=(e.clientX-r.left)*(width/r.width);at=Math.max(0,Math.min(n-1,bars.length?Math.floor((x-pad.l)/(w/Math.max(n,1))):Math.round((x-pad.l)/(w/Math.max(n-1,1)))))}
 const tone=(s:Series)=>`viz-${s.slot??1}`;
</script>

<div class="viz relative grid w-full gap-1" bind:clientWidth={width}>
 {#if series.length>1}<div class="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground" aria-hidden="true">{#each series as s (s.name)}<span class="inline-flex items-center gap-1.5"><svg width="18" height="8"><line x1="1" x2="17" y1="4" y2="4" class={tone(s)} stroke-width={s.bars?6:2} stroke-dasharray={s.dashed?'4 3':undefined}/></svg>{s.name}</span>{/each}{#if band}<span class="inline-flex items-center gap-1.5"><span class="viz-band inline-block h-2.5 w-4 rounded-sm"></span>Likely range</span>{/if}</div>{/if}
 {#if vals.length}
 <svg {width} {height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label} class="block touch-none select-none" onpointermove={move} onpointerdown={move} onpointerleave={()=>at=-1}>
  {#each ticks as t,i (i)}<line x1={pad.l} x2={width-pad.r} y1={yAt(t)} y2={yAt(t)} class="stroke-border" stroke-dasharray="3 3"/><text x={pad.l-6} y={yAt(t)} dy="0.32em" text-anchor="end" class="fill-muted-foreground text-[10px]">{tick(t)}</text>{/each}
  {#if lo<0}<line x1={pad.l} x2={width-pad.r} y1={yAt(0)} y2={yAt(0)} class="stroke-foreground/40"/>{/if}
  {#each xTicks as i (i)}<text x={xAt(i)} y={height-6} text-anchor={each?'middle':i===0?'start':i===n-1?'end':'middle'} class="fill-muted-foreground text-[10px]">{dateOf(xs[i])}</text>{/each}
  {#if shade}<path d={shade} class="viz-band"/>{/if}
  {#each series as s (s.name)}
   {#if s.bars}{#each s.values as v,i (i)}{#if num(v)&&v!==0}<rect x={barX(s,i)} y={Math.min(yAt(v),yAt(0))} width={barW} height={Math.max(1,Math.abs(yAt(v)-yAt(0)))} rx="2" class={[tone(s),'viz-fill',at===i?'opacity-100':'opacity-80']}/>{/if}{/each}
   {:else}<path d={path(s.values)} fill="none" class={tone(s)} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" stroke-dasharray={s.dashed?'5 4':undefined}/>
    <!-- A value with no value either side (a first day, a gap) has no line to sit on, so it shows as a dot. -->
    {#each s.values as v,i (i)}{#if num(v)&&!num(s.values[i-1])&&!num(s.values[i+1])}<circle cx={xAt(i)} cy={yAt(v)} r="3.5" class={[tone(s),'viz-fill']}/>{/if}{/each}{/if}
  {/each}
  {#if at>=0}<line x1={xAt(at)} x2={xAt(at)} y1={pad.t} y2={pad.t+h} class="stroke-foreground/40"/>{#each series as s (s.name)}{#if !s.bars&&num(s.values[at])}<circle cx={xAt(at)} cy={yAt(s.values[at]!)} r="4.5" class={[tone(s),'viz-fill stroke-background']} stroke-width="2"/>{/if}{/each}{/if}
 </svg>
 {#if at>=0}
  <div class="pointer-events-none absolute top-6 z-10 min-w-40 rounded-md border bg-background px-2.5 py-1.5 text-xs shadow-sm" style:left={`${Math.min(Math.max(xAt(at)-80,0),Math.max(width-180,0))}px`}>
   <div class="font-medium">{dateOf(xs[at])}</div>
   {#each series as s (s.name)}{#if num(s.values[at])}<div class="flex justify-between gap-4"><span class="inline-flex items-center gap-1.5 text-muted-foreground"><span class={[tone(s),'viz-fill inline-block size-2 rounded-full']}></span>{s.name}</span><span class="tabular-nums">{format(s.values[at]!)}</span></div>{/if}{/each}
   {#if band&&num(band.low[at])&&num(band.high[at])}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Likely</span><span class="tabular-nums">{format(band.low[at]!)} – {format(band.high[at]!)}</span></div>{/if}
  </div>
 {/if}
 {:else}<p class="label py-8 text-center">Nothing to draw yet.</p>{/if}
</div>

<style>
 /* The first three slots of the checked categorical palette, stepped again for night mode (html.dark) rather than flipped. */
 .viz { --viz-0:#868e96; --viz-1:#257de0; --viz-2:#f47230; --viz-3:#00b894; }
 :global(html.dark) .viz { --viz-0:#8b929a; --viz-1:#338ced; --viz-2:#e76624; --viz-3:#00a888; }
 .viz-0 { stroke:var(--viz-0); color:var(--viz-0); }
 .viz-1 { stroke:var(--viz-1); color:var(--viz-1); }
 .viz-2 { stroke:var(--viz-2); color:var(--viz-2); }
 .viz-3 { stroke:var(--viz-3); color:var(--viz-3); }
 .viz-fill { fill:currentColor; }
 rect.viz-fill { stroke:none; }
 .viz-band { fill:var(--viz-1); background:var(--viz-1); opacity:.14; }
</style>
