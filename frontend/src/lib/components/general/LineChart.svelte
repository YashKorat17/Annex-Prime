<script lang="ts" module>
 // One point of a LineChart: what happened (y) or, with future, what is expected (y) and its likely range (low to high).
 export type ChartPoint = { x: string; y?: number; low?: number; high?: number; future?: boolean };
</script>

<script lang="ts">
 // A single-series line: the past solid, the expected part dashed inside its shaded likely range, three recessive grid lines,
 // and a crosshair with a tooltip under the pointer (touch too). One series, so the page's heading names it and no legend is
 // drawn; every chart on the Predictions page also has a table view beside it.
 // tick formats the axis (short), format the tooltip (exact).
 let {points,format,tick=format,dateOf=(x:string)=>x,label,height=220,zero=true}:{points:ChartPoint[];format:(v:number)=>string;tick?:(v:number)=>string;dateOf?:(x:string)=>string;label:string;height?:number;zero?:boolean}=$props();
 let width=$state(640);
 const pad={l:78,r:10,t:10,b:24};
 let vals=$derived(points.flatMap(p=>[p.y,p.low,p.high].filter((v):v is number=>typeof v==='number'&&Number.isFinite(v))));
 let lo=$derived(zero?0:Math.min(...vals));
 let hi=$derived.by(()=>{const m=Math.max(...vals);const l=lo;return m>l?m+(m-l)*0.05:l+1});
 let w=$derived(Math.max(width-pad.l-pad.r,10));let h=$derived(height-pad.t-pad.b);
 const xs=(i:number)=>pad.l+(points.length<2?w/2:i*w/(points.length-1));
 const ys=(v:number)=>pad.t+h-(v-lo)/(hi-lo)*h;
 const line=(idx:number[])=>idx.filter(i=>typeof points[i].y==='number').map((i,k)=>`${k?'L':'M'}${xs(i).toFixed(1)},${ys(points[i].y!).toFixed(1)}`).join('');
 let past=$derived(points.map((p,i)=>p.future?-1:i).filter(i=>i>=0));
 // The expected part starts at the last real point, so the two parts join.
 let ahead=$derived.by(()=>{const f=points.map((p,i)=>p.future?i:-1).filter(i=>i>=0);return f.length&&past.length?[past[past.length-1],...f]:f});
 let band=$derived.by(()=>{const f=points.map((p,i)=>p.future&&typeof p.low==='number'&&typeof p.high==='number'?i:-1).filter(i=>i>=0);if(f.length<2)return '';
  return `M${f.map(i=>`${xs(i).toFixed(1)},${ys(points[i].high!).toFixed(1)}`).join('L')}L${f.slice().reverse().map(i=>`${xs(i).toFixed(1)},${ys(points[i].low!).toFixed(1)}`).join('L')}Z`});
 let ticks=$derived([lo,(lo+hi)/2,hi]);
 // A narrow chart (a phone) labels only its ends, so long labels never run into each other.
 let xTicks=$derived(points.length?[...new Set(width<520?[0,points.length-1]:[0,Math.floor((points.length-1)/2),points.length-1])]:[]);
 let at=$state(-1);
 function move(e:PointerEvent){const r=(e.currentTarget as SVGElement).getBoundingClientRect();const x=(e.clientX-r.left)*(width/r.width);at=Math.max(0,Math.min(points.length-1,Math.round((x-pad.l)/(w/Math.max(points.length-1,1)))))}
 let hover=$derived(at>=0?points[at]:undefined);
</script>

<div class="relative w-full" bind:clientWidth={width}>
 {#if vals.length}
 <svg {width} {height} viewBox={`0 0 ${width} ${height}`} role="img" aria-label={label} class="block touch-none select-none" onpointermove={move} onpointerdown={move} onpointerleave={()=>at=-1}>
  {#each ticks as t,i (i)}<line x1={pad.l} x2={width-pad.r} y1={ys(t)} y2={ys(t)} class={i?'stroke-border':'stroke-foreground/30'} stroke-dasharray={i?'3 3':undefined}/><text x={pad.l-6} y={ys(t)} dy="0.32em" text-anchor="end" class="fill-muted-foreground text-[10px] tabular-nums">{tick(t)}</text>{/each}
  {#each xTicks as i (i)}<text x={xs(i)} y={height-6} text-anchor={i===0?'start':i===points.length-1?'end':'middle'} class="fill-muted-foreground text-[10px]">{dateOf(points[i].x)}</text>{/each}
  {#if band}<path d={band} class="fill-foreground/10"/>{/if}
  <path d={line(past)} fill="none" class="stroke-foreground" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>
  {#if ahead.length>1}<path d={line(ahead)} fill="none" class="stroke-foreground" stroke-width="2" stroke-dasharray="5 4" stroke-linecap="round"/>{/if}
  {#if hover&&typeof hover.y==='number'}<line x1={xs(at)} x2={xs(at)} y1={pad.t} y2={pad.t+h} class="stroke-foreground/40"/><circle cx={xs(at)} cy={ys(hover.y)} r="4.5" class="fill-foreground stroke-background" stroke-width="2"/>{/if}
 </svg>
 {#if hover}
  <div class="pointer-events-none absolute top-1 z-10 min-w-36 rounded-md border bg-background px-2.5 py-1.5 text-xs shadow-sm" style:left={`${Math.min(Math.max(xs(at)-72,0),Math.max(width-160,0))}px`}>
   <div class="font-medium">{dateOf(hover.x)}</div>
   {#if typeof hover.y==='number'}<div class="flex justify-between gap-4"><span class="text-muted-foreground">{hover.future?'Expected':'Actual'}</span><span class="tabular-nums">{format(hover.y)}</span></div>{/if}
   {#if hover.future&&typeof hover.low==='number'&&typeof hover.high==='number'}<div class="flex justify-between gap-4"><span class="text-muted-foreground">Likely</span><span class="tabular-nums">{format(hover.low)} – {format(hover.high)}</span></div>{/if}
  </div>
 {/if}
 {:else}<p class="label py-8 text-center">Nothing to draw yet.</p>{/if}
</div>
