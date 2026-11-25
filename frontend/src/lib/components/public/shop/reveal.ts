// reveal: a shop section or card fades up the first time it comes into view (app.css .reveal); i staggers the cards of a
// row. Without IntersectionObserver it shows at once.
export function reveal(node: HTMLElement, i = 0) {
 node.classList.add('reveal');
 node.style.setProperty('--i', String(Math.min(Math.max(i, 0), 8)));
 if (typeof IntersectionObserver === 'undefined') { node.setAttribute('data-shown', ''); return; }
 const seen = new IntersectionObserver(entries => { if (entries.some(e => e.isIntersecting)) { node.setAttribute('data-shown', ''); seen.disconnect(); } }, { rootMargin: '0px 0px -32px 0px' });
 seen.observe(node);
 return { destroy() { seen.disconnect(); } };
}
