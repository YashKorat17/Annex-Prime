// The outline of the page that index.html shows while the code and the first figures are on their way (theme.js says which one:
// the workspace's, or that of a link's page). It stands over the page from the first paint and fades off it once there is
// something to see, so nobody looks at a white screen and nothing snaps into place.
import { calm } from './flight';
let gone = false;
export function bootDone() {
 if (gone) return;
 gone = true;
 const el = document.getElementById('boot');
 if (!el) return;
 if (calm() || !document.documentElement.dataset.boot) { el.remove(); return; }
 el.style.pointerEvents = 'none';
 const fade = el.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 380, easing: 'ease-out', fill: 'forwards' });
 // A page in the background runs no animations: it is taken away there all the same.
 const off = () => { clearTimeout(t); el.remove(); };
 const t = setTimeout(off, 900);
 fade.onfinish = off;
}
