// use:outside={close} closes a menu (a <details> or a popover) on a press outside it or on Escape.
// Menus must not close on focusout alone: iOS Safari (and some Android browsers) do not focus a tapped button,
// so focus leaves the menu with no element to go to and a focusout handler shut the menu before the tap on its
// own item landed. That is why switching company from the sidebar did nothing on iPhones. Pair it with
// closeOnTabOut, which only closes when focus really moves to something outside (keyboard Tab).
export function outside(node: HTMLElement, close: () => void) {
 const press = (e: PointerEvent) => { if (!node.contains(e.target as Node)) close(); };
 const key = (e: KeyboardEvent) => { if (e.key === 'Escape') close(); };
 document.addEventListener('pointerdown', press, true);
 document.addEventListener('keydown', key);
 return {
  update(next: () => void) { close = next; },
  destroy() { document.removeEventListener('pointerdown', press, true); document.removeEventListener('keydown', key); },
 };
}
// onfocusout for a <details> menu: closes it when keyboard focus moves to an element outside it, never when focus just drops (a tap).
export const closeOnTabOut = (e: FocusEvent & { currentTarget: HTMLDetailsElement }) => { const to = e.relatedTarget as Node | null; if (to && !e.currentTarget.contains(to)) e.currentTarget.open = false; };
