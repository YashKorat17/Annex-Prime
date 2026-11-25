// Asking a visitor of public AnnexMart to sign in: liking, following, sharing, messaging and saving take an AnnexOne account,
// so each opens the one dialog (mart/MartGate.svelte), which signs in or registers at the app and opens next there afterwards.
export const gate = $state<{ open: boolean; what: string; next: string }>({ open: false, what: '', next: '/profile' });
/** what: what the visitor tried ("like this post"); next: where AnnexOne opens once they are signed in. */
export function askSignIn(what: string, next = '/profile') { gate.what = what; gate.next = next; gate.open = true; }
