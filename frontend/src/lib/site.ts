// A shopping link can have its own web address, <slug>.<DOMAIN> (DOMAIN from the root .env, read when the frontend is built).
// There its shop starts at the root instead of /s/<token>; shopSlug is that slug, and '' on every other address.
export const domain: string = (import.meta.env.DOMAIN ?? '').toLowerCase();
// The root account's master console is a page of its own (master.html) at an address of its own, never a shop: MASTER_HOST (from
// the root .env too), or master.<DOMAIN> without one.
const masterHost: string = (import.meta.env.MASTER_HOST ?? '').toLowerCase() || (domain ? `master.${domain}` : '');
export const masterUrl = masterHost ? `https://${masterHost}/` : `${location.protocol}//master.localhost${location.port ? `:${location.port}` : ''}/`;
const slug = domain && location.hostname.endsWith(`.${domain}`) ? location.hostname.slice(0, -domain.length - 1) : '';
export const shopSlug = slug === 'master' || location.hostname === masterHost ? '' : slug;
