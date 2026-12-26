// Same rules as the API (util.rs), checked before a form is sent.
// Every name is stored with single spaces and each word starting with a capital while keeping typed capitals: "silver payal" → "Silver Payal", "RK gold" → "RK Gold".
const titleWord = (w: string) => { const [first = '', ...rest] = w; return first.toUpperCase() + rest.join(''); };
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
/** An Indian mobile number as its ten digits, without the +91, 0091, 91 or 0 before them; any other stays as it was typed (bare in the
 * server's contacts.rs, which does the same as it saves). */
export const bareNumber = (p: string) => { const d = p.replace(/\D/g, ''), n = /^(?:0{0,2}91|0)?([6-9]\d{9})$/.exec(d)?.[1]; return n && (!p.trim().startsWith('+') || d.length === 12) ? n : p.trim(); };
export const validGSTIN = (s: string) => !s || full(patterns.gstin).test(s);
// The domains Yahoo and Microsoft give addresses at, by country, each named (backend general/auth.rs): anybody can register a
// domain that only begins with a provider's name.
const countries: Record<string, string> = {
 yahoo: 'com in co.in co.uk fr de it es ca ie gr ro pl se no dk fi nl be pt hu at ch com.ar com.au com.br com.co com.hk com.mx com.my com.ph com.sg com.tr com.tw com.vn co.id co.il co.jp co.kr co.nz co.th co.za ne.jp',
 outlook: 'com in co fr de it es at be cl cz dk hu ie jp kr lv my ph pt sa sg sk com.ar com.au com.br com.gr com.tr com.vn co.id co.il co.th',
 hotmail: 'com fr de it es be ca ch cl cz dk fi gr hu lt lv my nl no ph rs se sg sk co.id co.il co.in co.jp co.kr co.nz co.th co.uk co.za com.ar com.au com.br com.hk com.tr com.tw com.vn',
 live: 'com in fr de it at be ca cl cn dk fi hk ie jp nl no ru se co.kr co.uk co.za com.ar com.au com.mx com.my com.ph com.pk com.pt com.sg',
};
export const isAllowedEmailDomain = (domain: string): boolean => {
 const d = domain.trim().toLowerCase();
 if (!d) return false;
 // Annex ecosystem
 if (d === 'anxme.in' || d.endsWith('.anxme.in')) return true;
 // Google / Gmail
 if (d === 'gmail.com' || d === 'googlemail.com' || d === 'google.com') return true;
 if (d.endsWith('.yahoo.com')) return true;
 const dot = d.indexOf('.'), name = d.slice(0, dot);
 if (Object.hasOwn(countries, name) && countries[name].split(' ').includes(d.slice(dot + 1))) return true;
 // Common trusted providers
 if (d === 'ymail.com' || d === 'rocketmail.com' || d === 'msn.com' || d === 'microsoft.com' || d === 'icloud.com' || d === 'me.com' || d === 'mac.com' ||
     d === 'zoho.com' || d === 'zoho.in' ||
     d === 'proton.me' || d === 'protonmail.com') return true;
 return false;
};
export const validEmail = (s: string) => {
 if (!s || s.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(s)) return false;
 const parts = s.split('@');
 return parts.length === 2 && isAllowedEmailDomain(parts[1]);
};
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
