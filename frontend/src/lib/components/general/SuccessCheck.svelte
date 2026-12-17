<!-- A success toast's tick (ui/sonner): the circle draws, the tick follows and the whole pops once. Still with reduced motion. -->
<svg viewBox="0 0 24 24" class="check size-4 text-green-600" aria-hidden="true"><circle class="c" cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="2"/><path class="t" d="M7.5 12.5l3 3 6-6.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>

<style>
 .check{animation:pop .4s cubic-bezier(.2,1.5,.4,1) .45s both}
 .c{stroke-dasharray:63;stroke-dashoffset:63;animation:draw .4s ease-out forwards}
 .t{stroke-dasharray:16;stroke-dashoffset:16;animation:draw .25s ease-out .35s forwards}
 @keyframes draw{to{stroke-dashoffset:0}}
 @keyframes pop{0%{transform:scale(1)}50%{transform:scale(1.25)}100%{transform:scale(1)}}
 @media (prefers-reduced-motion:reduce){.check,.c,.t{animation:none}.c,.t{stroke-dashoffset:0}}
</style>
