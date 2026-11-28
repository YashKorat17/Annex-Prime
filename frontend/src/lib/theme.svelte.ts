// Night mode for this device: light (the default), dark, or as the device is set (system). public/theme.js applies it
// before the page paints; this keeps it in step while the app runs, also when the device turns dark at night.
export type Theme = 'light' | 'dark' | 'system';
const key = 'annex:theme';
const read = (): Theme => { try { const t = localStorage.getItem(key); return t === 'dark' || t === 'system' ? t : 'light'; } catch { return 'light'; } };
export const theme = $state({ mode: read() });
const media = typeof matchMedia === 'function' ? matchMedia('(prefers-color-scheme: dark)') : undefined;
export function applyTheme() {
 const dark = theme.mode === 'dark' || (theme.mode === 'system' && !!media?.matches);
 document.documentElement.classList.toggle('dark', dark);
 document.querySelector('meta[name="theme-color"]')?.setAttribute('content', dark ? '#0a0a0a' : '#ffffff');
}
export function setTheme(t: Theme) { theme.mode = t; try { localStorage.setItem(key, t); } catch { /* no storage */ } applyTheme(); }
media?.addEventListener('change', () => { if (theme.mode === 'system') applyTheme(); });
