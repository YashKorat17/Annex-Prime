// Same rules as the API (backend/internal/app/validate.go), checked before a form is sent.
// Every name is stored with single spaces and only each word's first letter capital: "SILVER payal" → "Silver Payal".
const titleWord = (w: string) => { const [first = '', ...rest] = w; return first.toUpperCase() + rest.join('').toLowerCase(); };
export const titleWords = (s: string) => s.trim().split(/\s+/).filter(Boolean).map(titleWord).join(' ');
// A group inside a group: "shop/front counter" → "Shop / Front Counter". Mirrors the API's groupPath.
export const groupPath = (s: string) => s.split('/').map(titleWords).filter(Boolean).join(' / ');
export const patterns = {
 phone: String.raw`\+?[0-9\(][0-9 \(\)\-]{5,18}[0-9]`, // escaped for the browser's v-flag pattern attribute
 gstin: '[0-9]{2}[A-Z]{5}[0-9]{4}[A-Z][1-9A-Z]Z[0-9A-Z]',
 pan: '[A-Z]{5}[0-9]{4}[A-Z]',
 pincode: '[1-9][0-9]{5}',
 hsn: '[0-9]{4,8}',
 slug: '[a-z0-9]+(-[a-z0-9]+)*',
 username: String.raw`[a-zA-Z0-9][a-zA-Z0-9._\-]{2,29}`, // stored in lower case
 otp: '[0-9]{6}',
};
const full = (p: string) => new RegExp(`^(?:${p})$`);
export const validPhone = (p: string) => { const digits = p.replace(/\D/g, '').length; return full(patterns.phone).test(p) && digits >= 7 && digits <= 15; };
export const validGSTIN = (s: string) => !s || full(patterns.gstin).test(s);
export const validEmail = (s: string) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(s) && s.length <= 254;
// Sets an input's value and tells bindings about it; unchanged values stop the input event repeating.
function setValue(el: HTMLInputElement, value: string) {
 if (el.value === value) return;
 const [start, end] = [el.selectionStart, el.selectionEnd];
 el.value = value;
 if (document.activeElement === el && start !== null) el.setSelectionRange(start, end);
 el.dispatchEvent(new Event('input', { bubbles: true }));
}
// Upper-cases codes such as GSTIN and PAN as they are typed, so what people see is what is saved.
export function upper(e: Event) { const el = e.currentTarget as HTMLInputElement; setValue(el, el.value.toUpperCase()); }
// Lower-cases web addresses as they are typed.
export function lower(e: Event) { const el = e.currentTarget as HTMLInputElement; setValue(el, el.value.toLowerCase()); }
// Gives each word of a name a capital first letter as it is typed.
export function title(e: Event) { const el = e.currentTarget as HTMLInputElement; setValue(el, el.value.replace(/\S+/g, titleWord)); }
