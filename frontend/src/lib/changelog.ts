// What changed in each version of AnnexOne, newest first: the Changelog page (/changelog) shows it. Every change to the app
// adds its lines here, under the version in the VERSION file (bumped for the change), so the page always says what the running
// version did. AnnexOne Desktop's own changes carry its version in desktop.
export interface Release { version: string; date: string; changes: string[]; desktop?: { version: string; changes: string[] } }

export const changelog: Release[] = [
 {
  version: '1.27', date: '2026-11-26',
  changes: [
   'Products have their barcode back beside the QR code: Download barcode and Instant print barcode (in a product’s More menu and on its row’s right-click menu), with the built-in 50 × 25 mm barcode label. The barcode holds the product’s QR code value: its code, or the barcode saved on it.',
   'The camera scanner reads QR codes again where the browser has no barcode reader of its own (Windows, AnnexOne Desktop, iPhone): the server now lets its decoder start, and a scanner that cannot start says so instead of reading nothing.',
  ],
  desktop: { version: '1.9.2', changes: ['The product barcode label is back. A product layout of your own stands in only for AnnexOne’s default product label (the QR label), so Instant print barcode always prints the barcode label.'] },
 },
 {
  version: '1.26', date: '2026-11-26',
  changes: [
   'Every user has a username: a new team member is added with one, and an account made without one chooses it before going on.',
   'Statistics: the sale and purchase rates and wastages saved there count profit only; the product’s own rates and wastages, and what bills fill in, no longer change.',
   'Works: a tab for each employee, with how many of their works are unfinished; New work from an employee’s tab starts with that employee.',
   'Products print only their QR code, three ways: Download QR code, Instant print QR code and Print label (with or without weight). The barcode label and other print choices are gone.',
   'Settings → Printing has a Products page: the layout, computer, printer and copies Instant print QR code uses, and the label size Print label prints at.',
   'Settings → Printing: label pages (Racks, Products) and pages sent to a label or receipt printer no longer offer a sheet’s page size, orientation, margins or text size; their layouts list only label (or receipt) layouts.',
   'The camera scanner reads barcodes too (EAN, UPC, Code 128, Code 39 and more) as well as QR codes; a product’s QR code field can hold the barcode already on it.',
   'This Changelog page: every version and what it changed.',
  ],
  desktop: { version: '1.9.1', changes: ['Product layouts: one product label (the QR label) that Instant print QR code prints with, or your own layout for products in its place; the built-in barcode label is gone.'] },
 },
 { version: '1.25', date: '2026-11-26', changes: ['Statistics and profit inside AI insights, with general defaults, 1, 2 and 6 month ranges, profit forecast charts, and forecasts that learn from their errors and patterns.', 'The latest shadcn-svelte components across the app.'] },
 { version: '1.24', date: '2026-11-26', changes: ['Shop sites get search engine pages (SEO).', 'Shop accounts live in each shop’s own SQLite database.', 'Settings rebuilt with shadcn components; clean-up.'] },
 { version: '1.23', date: '2026-11-26', changes: ['Scale controls on F9 and F10, layout sync and selection, quicker precise labels with weight, metal precision.'] },
 { version: '1.22', date: '2026-11-25', changes: ['Shops with customer accounts, a Trending now grid and four order steps.', 'Received and Sent orders, with orders from links.', 'A company password and an emailed code on registering; three device choices for private companies.'] },
 { version: '1.21', date: '2026-11-25', changes: ['Delivery slips.', 'A UPI QR code at the retail counter.', 'A company type on new companies; M-Pins added from inside each company.'] },
 { version: '1.20', date: '2026-11-25', changes: ['Retail and wholesale shopping links as full stores.', 'Split payments on AnnexOne’s PhonePe account.', 'AnnexMart only inside the app.'] },
 { version: '1.19', date: '2026-11-25', changes: ['AnnexMart on its own address.', 'PhonePe payment links and plan checkout.', 'AnnexOne Desktop label layouts with auto-print and add to stock.'] },
 { version: '1.18', date: '2026-11-25', changes: ['AnnexMart: profiles, reels and messages, with public pages, likes, blocks and a verified badge.', 'Expenses and incomes.', 'AES invoice acceptance; picking many invoice lines at once.'] },
 { version: '1.17', date: '2026-11-24', changes: ['Product labels with the weight from the scale.', 'A password for each company, and private companies.', 'General counted by the piece.'] },
 { version: '1.16', date: '2026-11-24', changes: ['Follows and follow back; messages between businesses; ranked reels; videos of any length.', 'The old AnnexOne Shop removed.'] },
 { version: '1.15', date: '2026-11-24', changes: ['Each print page lists only the details it prints; the logo moves to Business.', 'States picked from a list; AES by business; metal stock day by day; bills settle by payments; customer dues notify.', 'Business profiles with posts, reels and stories; sign out of all devices.', 'Fine kept to the metal’s decimals, so bills, statements and balances add up to what they show.'] },
 { version: '1.14', date: '2026-11-23', changes: ['Print settings page by page; products show on links and the shop.', 'Scan racks on bills; the phone scanner beeps and asks.', 'AnnexOne Desktop shows by name with its own title bar; plans open Instant Print, layouts, scale and scanner one by one.'] },
 { version: '1.13', date: '2026-11-23', changes: ['A customer’s fine shows receivable in green and payable in red.', 'Orders convert to an invoice step by step.'] },
 { version: '1.12', date: '2026-11-21', changes: ['Long bills printed two a page get a full portrait page.', 'Invoices warn of short stock when issued, and fill it.', 'AnnexOne Printing is now AnnexOne Desktop.'] },
 { version: '1.11', date: '2026-11-21', changes: ['Planner, order reminders and converting orders.', 'Instant Print checks a computer is online; M-Pins last 60 days.'] },
 { version: '1.10', date: '2026-11-20', changes: ['The analytics engine feeds the AI page’s own tabs.'] },
 { version: '1.9', date: '2026-11-20', changes: ['The analytics engine on the AI page; every AI tab explains its numbers.', 'A second tab no longer signs out the first.'] },
];
