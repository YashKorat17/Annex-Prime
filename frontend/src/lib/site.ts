// A shopping link can have its own web address, <slug>.<DOMAIN> (DOMAIN from the root .env, read when the frontend is built).
// There its shop starts at the root instead of /s/<token>; shopSlug is that slug, and '' on every other address.
export const domain: string = (import.meta.env.DOMAIN ?? '').toLowerCase();
// master.<DOMAIN> is the root account's master console (its own page, master.html), never a shop.
export const masterUrl = domain ? `https://master.${domain}/` : `${location.protocol}//master.localhost${location.port ? `:${location.port}` : ''}/`;
const slug = domain && location.hostname.endsWith(`.${domain}`) ? location.hostname.slice(0, -domain.length - 1) : '';
export const shopSlug = slug === 'master' ? '' : slug;
// AnnexMart's own address (mart.ts): annexmart.<the domain's parent>, or DOMAIN_MART when set; annexmart.localhost in development.
// Every page there is public AnnexMart's.
const parentOf = (d: string) => { const labels = d.split('.'); return labels.length > 2 ? labels.slice(1).join('.') : d; };
export const martHost: string = ((import.meta.env.DOMAIN_MART as string | undefined) || (domain ? `annexmart.${parentOf(domain)}` : 'annexmart.localhost')).toLowerCase();
export const onMart = location.hostname === martHost;
