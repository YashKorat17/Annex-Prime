// A shopping link can have its own web address, <slug>.<DOMAIN> (DOMAIN from the root .env, read when the frontend is built).
// There its shop starts at the root instead of /s/<token>; shopSlug is that slug, and '' on every other address.
export const domain: string = (import.meta.env.DOMAIN ?? '').toLowerCase();
export const shopSlug = domain && location.hostname.endsWith(`.${domain}`) ? location.hostname.slice(0, -domain.length - 1) : '';
// Calls are locked for now (callsLocked in the API's calls.go): no Calls page, menu item, ringing, live show invite or shop
// call button. Set this to true there and here to bring them back.
export const callsOn = false;
