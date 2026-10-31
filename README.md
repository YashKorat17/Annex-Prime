# AnnexPrime

A local full-stack workspace for gold and silver businesses, built with Svelte 5, TypeScript, Tailwind CSS, shadcn-svelte, Go Gin, MongoDB, Redis and Qdrant. The interface uses Inter and a black-and-white theme.

## Run on Windows with WSL Ubuntu

Prerequisites: Node.js 22.12+ (tested with 26.5), Go 1.25+, WSL Ubuntu, Docker Engine and the Compose plugin available inside Ubuntu. The generated `frontend/package-lock.json` and `backend/go.sum` pin dependencies.

Install dependencies once from PowerShell:

```powershell
cd 'F:\Annex Prime\frontend'
npm ci
cd '..\backend'
go mod download
```

Start everything from one PowerShell terminal in `F:\Annex Prime`:

```powershell
.\scripts\Start.ps1
```

It asks, and Enter takes the default:

1. **Start the databases?** If yes, which: MongoDB, Redis, Qdrant (Enter starts all three).
2. **What should run?** Frontend and backend, frontend only, backend only, or nothing else.
3. **Which MongoDB?** The Windows MongoDB service on 127.0.0.1:27017 (default) or the Docker container `annexprime-mongo-1` in WSL on 127.0.0.1:27018. The script only starts what already exists; it never creates a MongoDB container.
4. **Where should the frontend listen?** This PC's network address over HTTPS (default; phones and tablets on the Wi-Fi, camera scanning) or this PC only (`http://localhost:5173`).
5. **How should the backend run?** With [air](https://github.com/air-verse/air) (default; rebuilds and restarts on every Go change, configured in `backend/.air.toml`) or `go run` once.

`.\scripts\Start.ps1 -Defaults` takes every default without asking. `-HostIp 192.168.x.x` picks the network address when it chooses the wrong adapter, and `-Port` changes the frontend port. Ctrl+C stops everything the script started.

The app needs MongoDB as a replica set, because it uses transactions. The first time you choose the Windows MongoDB service, the script explains this and, in an administrator PowerShell and only after you agree, adds `replication: replSetName: rs0` to the service's `mongod.cfg` (keeping a `.bak` copy), restarts the service and initiates the replica set; the other databases on it keep working. If the Windows MongoDB has no `annexprime` database yet, it offers to copy the data from the Docker container. Redis and Qdrant run as the existing Docker containers `annexprime-redis-1` and `qdrant` in WSL; create the project containers once from WSL with `docker compose up -d` if they do not exist. While Docker databases are in use the script keeps WSL awake.

Every setting lives in one ignored file, `.env` next to `compose.yaml` (`.env.example` lists them all with their defaults). The script adds any setting missing from it, taking the value from an older `backend/.env` when there is one, and makes a random Redis password once, shared by Compose and the API and never printed; it never changes a value you set. The API reads `.env` (and `backend/.env` only for settings `.env` lacks); environment variables supplied by the host take precedence, and the script sets `MONGODB_URI` and `APP_ORIGIN` for the choices made. `FRONTEND_PORT`, `WSL_DISTRO` and `HOST_IP` in `.env` are the script's defaults.

## Run in production on this PC

Two scripts run the finished app: built once, served by the API itself over HTTPS on `PROD_PORT` (443 by default) to this PC and to phones and PCs on the Wi-Fi, in production mode (secure cookies, exact origins, no development shortcuts). They use the business database (`MONGODB_DATABASE`), its search collection and backups. Development never touches them: when `APP_ENV` is not `production`, the API works on its own copy, `DEV_MONGODB_DATABASE` (default `annexprime_dev`), with its own search collection (`DEV_QDRANT_COLLECTION`) and backups (`DEV_BACKUP_DIR`). The first time `Start.ps1` runs the backend, it offers to fill the development database with a copy of the business data (read only, leaving out its backups). Uploaded files are shared.

```powershell
.\scripts\Production-WindowsMongo.ps1   # MongoDB as the Windows service (127.0.0.1:27017), not a container
.\scripts\Production-WSLMongo.ps1       # MongoDB as the Docker container annexprime-mongo-1 in WSL (127.0.0.1:27018)
```

Both start Redis and Qdrant from their WSL containers, build the frontend (`frontend/dist`) and the API (`backend/bin/annexprime.exe`), and print the addresses; `-NoBuild` reuses the last build. Production emails sign-up and password-reset codes, so fill `SMTP_HOST`, `SMTP_PORT`, `SMTP_USER`, `SMTP_PASSWORD` and `SMTP_FROM` in `.env` first (for Gmail, an app password); the scripts stop and say so otherwise. MongoDB without a password is accepted only on 127.0.0.1. The HTTPS certificate is the same self-signed one as development, so each browser warns once. Allow `annexprime.exe` through Windows Firewall on Private networks, or run the `New-NetFirewallRule` command the script prints.

## Run on a real server with Docker

`Dockerfile` builds one small image with the API and the built app; `compose.production.yaml` runs it with MongoDB (a replica set with a password), Redis, Qdrant and Caddy, which gets and renews a free HTTPS certificate for your domain. On a Linux server with Docker: point the domain's DNS at the server, open ports 80 and 443, copy the project, copy `.env.example` to `.env`, fill in `DOMAIN`, `MONGO_PASSWORD`, `MONGO_KEY`, `REDIS_PASSWORD`, `QDRANT_API_KEY` and `SMTP_*`, then run `docker compose -f compose.production.yaml up -d --build`. Only Caddy is published; uploaded files and backups live in the `app_data` volume. Bring data across by restoring a backup .zip from the app's **Backups** page, or with `mongodump`/`mongorestore`.

Open **https://localhost:5173** (or **http://localhost:5173** when the frontend runs on this PC only). Pages have their own addresses (`/customers`, `/customers/<id>`, `/customers/<id>/edit`, `/metal-stock`, `/scanner`, `/files`, `/backups`); signing out or an ended session leads to `/login`. The API listens on **127.0.0.1:8080**. Vite proxies `/api` to Gin so browser requests use one origin. No database port is exposed to the LAN. The Compose file is for local development; do not use `docker compose down -v` unless you intentionally want to remove all local database volumes.

## Use it from phones and tablets on your Wi-Fi

With the frontend on the network address, the script prints two addresses: `https://localhost:5173` for this PC and `https://<this PC's Wi-Fi IP>:5173` for other devices. Only the Vite frontend listens on the network. It proxies `/api` to the Go API, which stays on 127.0.0.1, and the API accepts changes from exactly these browser origins. If another device cannot connect, allow Node.js through Windows Firewall for Private networks when Windows asks, or run the `New-NetFirewallRule` command the script prints in an administrator terminal. Make sure the Wi-Fi network is set to Private in Windows.

HTTPS is there for the camera: browsers only let a page use the camera on HTTPS or on localhost. The script creates a self-signed certificate for this PC's addresses with `scripts/dev-cert.go` (Go standard library only) and keeps it in `.local/https/`, which is not committed. It is reused until the Wi-Fi IP changes or it is nearly a year old. Because no public authority signed it, each phone or browser warns the first time: choose **Advanced**, then continue to the site.

To scan a QR label, open **Search** (the magnifier at the top, or Ctrl K) and press **Scan**. The phone asks for camera permission, then the rear camera reads the label and opens its product. Labels printed before QR codes became editable still open their product. A USB or Bluetooth barcode scanner also works: it types the code into **Search** and presses Enter. On plain HTTP, phones cannot use the camera; scanners and typing still work.

### Scanning into an invoice or a rack from a phone

Make the invoice (or order or estimate) on the laptop and open the same app on the phone. On the laptop, press **Scan with phone** (F8) in **Add a line**: a pairing QR code appears. On the phone, open **Scanner** in the sidebar and scan that code first, then scan products: each one appears in the laptop's line entry with its touch and wastage, the weight field ready; products scanned while a line is being entered wait their turn. Scanning a rack on the phone lists what is on it: tap a line to bill it from that rack, or choose **Store the next lines on** the rack (for a purchase). A rack's **Add stock** has the same **Scan with phone** button, and **Scan with camera** uses the laptop's own camera. Beside the pairing QR code the laptop shows how many devices are connected, and who: a paired phone says hello every 20 seconds and drops off after 45 seconds of silence. The scans travel through the API and Redis to the laptop as server-sent events; nothing is stored, and a pairing works only within the same company.

## Product search with Qdrant

Search uses the Qdrant server already running in WSL (`QDRANT_URL`, default `http://127.0.0.1:6333`). The API keeps its own collection (`QDRANT_COLLECTION`, default `annexprime_records`) with one point per record of every module, filtered by company and module through payload indexes; it replaces the earlier `annexprime_record_search` and `annexprime_product_search`. MongoDB stays the source of truth: the API re-syncs every record into Qdrant each time it starts, updates the point when a record is created, edited or deleted, and searches MongoDB alone whenever Qdrant is unavailable.

A search is hybrid. It returns an exact QR code or code match first, then records that contain the typed text (name, code, customer, phone, business, email, GSTIN, address, HSN, category, purity, line products, rack products), with records named by it first, then Qdrant's spelling-tolerant matches. Records are indexed as sparse vectors (with IDF weighting) of words and character trigrams of every name, code, phone (also as bare digits), address, note, status and date, so spelling mistakes still match (`silvr paayal` finds "Silver Payal", `9876543210` finds "+91 98765 43210"). This is spelling-level matching, not meaning-level; a sentence-embedding model would be needed for "band" to find "ring".

MongoDB indexes cover every list and lookup: each company's records by kind and date, unique codes and QR codes, what uses a customer, product or payment, the activity log by record and by module, files, images and backups.

## Using the workspace

Open the app and choose **Register your business**. Registration asks for the business details (name, company ID, business type, phone, address, city, state, PIN code, optional GSTIN and PAN), then the owner's name, username, email and password, then a 6-digit code emailed to that address. Codes expire after 10 minutes, work once and are cancelled after five wrong tries. Without `SMTP_HOST` (development only) the API prints each code in its terminal instead of emailing it. **Forgot password** emails a code the same way, sets a new password and signs that account out everywhere. Sign in with your email or username and your password; set the username under **Settings → Your account**. An email, a username, a company ID and a company's GSTIN each belong to one account across all companies, so a second one is refused (customers' emails and GSTINs are not limited). Owners can add staff, accountants, managers, viewers and administrators from **Team**, and edit the business details in **Settings**.

Names are stored with only each word's first letter capital ("SILVER payal chain" becomes "Silver Payal Chain"): customer, business, product, category, rack, stock group, team member and company names, city and state. Name fields change as you type. Forms check the same rules as the API before sending (phone 7–15 digits, GSTIN, PAN, PIN code, HSN, email), and every API reply carries a message that the app shows. JSON replies are gzip-compressed.

The layout has a sidebar grouped into Sales, Inventory, Finance and Workspace (collapsible on desktop, a drawer on phones), a header with breadcrumbs, the **Gold | Silver** switch, search and an account menu, and a footer. Every list row has View, Edit, Delete and Print. Every record can be edited and deleted: editing an issued invoice or a payment reverses what it posted (stock, rack weight, the party balance, the invoice it paid, metal stock) and posts the corrected one, in one transaction; deleting reverses it. Two things wait, with the reason shown: an invoice with payments set against it (edit or delete those payments first), and a metal stock entry made by a fine payment (it follows its payment). Saves and deletes show at once; balances and stock refresh behind them. Invoices, estimates, orders, payments, expenses and metal stock entries print as their PDF, so Print and PDF follow the print settings; customers and products print their page, and a rack its label.

**Settings** has tabs: Business, Metal and weights, Notifications, Racks, Printing, Labels and Your account (`/settings?tab=printing` opens one). **Racks** turns on rack auto-remove: a rack line at or under the set weight comes off its rack when, for 1, 2, 6 or 12 months or a set number of days, its weight has not changed and no issued invoice has that product at that touch. Only the rack changes, product stock stays, and each removal is in the activity log as "Automatic". It runs on save and then hourly. **Notifications** emails the business email, or up to five addresses set there, as soon as a sale, stock adjustment or rack change leaves a product at or under its minimum stock (its own, or one of its stock groups'); each product is emailed once each time it goes low. Emails need `SMTP_*`; without `SMTP_HOST` development prints them in the API terminal.

**Settings → Printing** (owner and administrators) sets, for everyone in the business: the page size (A4, A5, Letter, Legal); one or two copies a page (two put the copies side by side on a landscape sheet, such as two A5 on an A4, with a cut line); which copies print (Original, Duplicate, Triplicate, each marked at the top); which business details (type, address, phone, email, GSTIN, PAN), customer or supplier details (business name, address, phones, email, GSTIN) and document parts (HSN, bags, balance before and after, notes, comments) show; and the authorised signature: an uploaded signature or stamp image under "For <business>", with its label (Authorised Signatory by default), or a blank line to sign on.

The app works in one metal at a time. **Settings → Metal and weights** says whether the business works in gold and silver (the Gold | Silver switch in the header changes the metal for that browser tab, which opens in the metal set there) or only in one (no switch). The same tab sets how many decimals (0–3) weights and fine show on screen, in PDFs and printouts; stock and entries keep every milligram. Products, invoices, estimates, orders, payments, metal stock and the overview show only that metal, and new ones are saved in it; a bill takes only products of its own metal. Customers, racks and expenses belong to both: a customer shows one closing fine, the chosen metal's, while the amount (₹) balance is shared. Opening a record of the other metal (from search, a link or a scan) switches the app to it.

The modules include:

- Customers with business name and details, several phone numbers, address, state, GSTIN, opening amount, opening fine gold and silver (each entered while working in that metal), credit and debit limits, their latest bills and payments, and account statements that start from the opening amount and show the chosen metal's fine. A statement (on screen and as a PDF) has two parts, invoices and then payments, each with its own totals and the running balance.
- Products with category, HSN, tax slab (3% by default), QR code (the product code unless you set one), details, up to 8 images, sale and purchase rates per gram, sale and purchase wastage, a minimum stock, and stock held as weight per touch (purity). Stock changes through **Adjust stock**, or by editing the product's stock lines; both need a reason, kept in the activity log. When stock falls below what racks hold at that touch, the difference comes off the racks, the heaviest line first. A product is Gold or Silver: the metal the app was working in when it was added.
- Stock groups inside each product: a named touch range such as 40–50% with its own minimum stock. Editing a product shows each group's stock lines, and their weights can be changed there.
- **Product groups** such as Chain hold many products of one metal; **rack groups** such as Front Counter hold many racks. **Product group** on the Products list and **Rack group** on the Racks list name a group and tick what is in it, starting from the ticked rows; a product or rack also takes its group on its form. **Group wise** on both lists shows each group with its products or racks and total weight, and there a group can be renamed, changed or deleted. Deleting a group leaves its products or racks.
- **Low stock PDF** on the Products list and the Overview: the working metal's products and stock groups at or under their minimum, by product group, with what is short.
- **Bulk edit** on the product list changes the ticked products, or all listed (search narrows the list), in one step: sale and purchase rate, sale and purchase wastage, minimum stock, tax slab, category, HSN, and new stock groups. Boxes left blank stay as they are; a stock group named like one a product already has replaces that group. If any product refuses the change, none change, and each change is in the activity log.
- Racks: storage places with a name, their own QR code, and the products kept there by touch and weight. **Shift stock** moves all or part of a rack line to another rack (product stock stays the same). On a rack, **Add stock** finds a product by searching its name, by a barcode typed or scanned into the same box, or with the camera, then takes a touch and weight: the weight goes onto the rack and into the product's stock at that touch; **Already in stock** only places it on the rack, up to what no rack holds yet. **Update stock** (or **Edit**) opens the rack's lines: weight added enters product stock, and weight removed, or a line moved to another product or touch, leaves it, unless **Only record what sits on this rack** is ticked. Deleting a rack leaves product stock as it is. On a bill, the touch suggestions list the latest added and the heaviest, then the next 3 by weight, from the chosen rack or from all the product's stock (each with the rack holding the most of it, which fills in as the rack). A purchase billed at one purity and stored at another keeps both: **Stock purity** on the line stores the stock, and the rack line, at its own touch while the bill and the party's fine stay at the billed touch. Ticked racks in the list can be deleted together after one confirmation that lists them. A rack prints and exports only as its label (**Print label**, **Label PDF**; ticked racks, or all listed, from the rack list), one page per rack at the paper size and margin set in **Settings → Labels** for this computer (4 × 6 inch until changed). From 90 × 130 mm up the label has the name in large type, the QR code, and every product type on it with touches and weight; a smaller one, such as 50 × 25 mm, holds the QR code and the name side by side (one above the other on a tall label), with the name as large as it fits. Product QR labels have their own size in the same tab. A rack's page and its form each have **Single** and **Group wise** tabs: Group wise lists the lines under each product's stock groups, and in the form their weights can be changed there. The product page and the products list show which racks hold the product.
- Weight-based invoices with bag rows. **Save invoice** (at the top of the form, beside the title) issues it at once: stock and the party balance post as it saves; there is no draft step. Each added line has **Edit** (its values go back into the line entry; **Update line** puts it back in place) and remove. Product boxes on bills and racks also ask the Qdrant search, so misspelt names ("paayal") still find the product. Invoices saved as drafts by earlier versions keep an **Issue invoice** button; net = weight − total bag weight; fine = net × (touch + wastage). Each line can name a rack: a purchase (or sales return) line stores its net weight on that rack when issued, and a sale (or purchase return) takes it off, which needs that much there. The invoice list shows each bill's fine; while choosing the customer, the form shows their balance and fine now and after the bill. Issuing records the party's balance and fine just before and after, shown on the invoice, in the list and in the PDF. Each invoice is a **Tax invoice** (each line taxed at its product's slab) or **Without tax** (no tax on any line). The tax follows the party's state: a party in the company's state pays CGST and SGST, each half the slab (1.5% + 1.5%), and one in another state pays IGST (3%). The state codes of both GSTINs decide when both have one, otherwise the state names; a customer without a state counts as local. A saved bill keeps the choice. When a bill takes the party over their credit or debit limit, a warning stays at the top of the form with the amount over; the bill can still be saved. Issuing deducts the weight from that touch. Editing or deleting an invoice reverses what it posted. Payment allocation and downloadable PDFs.
- Estimates with conversion to an invoice (issued at once).
- Orders with product lines priced like invoices and a delivery date, moving open → in progress → ready → completed (or cancelled). Open orders can be edited; a ready order is invoiced into an issued sales invoice and completed.
- Payments: one payment holds any number of rows: cash (amount and method: Cash, Bank transfer, UPI, Card, Cheque), fine metal, and fine cuts, each at its own rate. A fine cut settles fine at a rate per gram: received, 25 g at ₹100/g takes 25 g off what the customer owes in fine and adds ₹2,500 to what they owe in ₹. The form shows the party's ₹ balance and fine before, the change, and after; each payment keeps them, shown on the payment, in the list and on the receipt PDF. Cash can be set against an issued invoice. Fine received adds to **Metal stock**; fine paid out removes it.
- **Metal stock**: the company's fine gold and silver, shown for the chosen metal. Add or remove metal by hand with a name and weight; the balance never goes below zero. Manual entries can be edited (a new weight or direction moves the balance by the difference) and deleted, which reverses them; entries made by fine payments follow their payment. **Stock check** records the fine you weighed on a date against the computer's stock for that date and shows the difference; it changes nothing, so add or remove an entry to correct the stock. **Statement** shows the opening balance, every entry added or removed with the running balance, each stock check with its physical stock, computer stock and difference, and the closing balance for a date range, with a PDF.
- Expenses with categories and payment methods.
- **Files**: upload PDFs, images, Word, Excel, CSV, text or ZIP files (25 MB each) and MP4, MOV or WebM videos (2 GB each), view images and PDFs, play videos, download, and delete. A video plays while it loads: the browser fetches only the pieces it needs (HTTP byte ranges), so a long one starts at once and can be skipped through without downloading it all. Videos stay in the upload folder and are left out of backups, so copy that folder when moving to a new server.
- **Uploads** (product photos, the print signature and files) are stored on disk under `UPLOAD_DIR` (default `uploads` at the project root) as `<company id>/<products|signatures|files>/<year>/<month>/<id>.<ext>`; MongoDB keeps each one's company, use, original name, type, size and path. Photos are shrunk in the browser (longest side 1600 px) and may be up to 5 MB. When the API first starts on this version it moves images that earlier versions kept inside MongoDB, and files kept under `FILES_DIR/<company>/<id>`, into that layout; the old `backend/data/files` copies stay until you delete them.
- **Backups** (owner and administrators): one .zip per backup with every record, image, uploaded file, team account and the activity log. A backup runs automatically each day and the newest seven are kept; **Back up now**, download, upload a downloaded backup, and (owner only) restore. Restoring first saves a safety backup, then replaces records, images and files; team accounts, business details and the activity log are kept. Backups live under `BACKUP_DIR`.
- Search everywhere (Ctrl K and each list) uses Qdrant vectors for every module, not only products, so misspellings still match.
- An activity log of every change. Owners and administrators can see it.
- Keyboard shortcuts (**?** lists them): Alt+N new record, Alt+I invoices, Alt+P payments, Alt+O orders, Alt+M metal stock, / searches the list. On invoices, orders and estimates: F2 product, F4 customer, Enter in weight, touch, wastage or rate adds the line (also Alt+L), F8 scan with phone. On payments: F4 party, Alt+1, Alt+2, Alt+3 add a cash, fine or fine cut row, Alt+R received or paid. On metal stock: Alt+R add or remove. Alt+S or Ctrl+Enter saves a form.

Amounts are integer paise, weights integer milligrams, and touch, wastage and tax hundredths of a percent. Invoice totals are calculated by the API from the product master, never from prices sent by the browser. The tax slab is an input; the application splits it by state as above but does not decide which rate applies to a business.

Issuing an invoice atomically changes its status and deducts stock. Recording a payment atomically updates its invoice balance and creates the payment record. Estimate conversion, stock changes, and relevant audits are committed with database transactions. MongoDB must run as a replica set for these operations.

## Deletion and audit history

MongoDB fields use short names (`cus_id`, `inv_id`, `s_rate`, `pro_id`, `c_at`); the API's JSON keeps descriptive names. The model in `backend/internal/app/models.go` lists every pair. The metal is stored as `c: "G"` or `c: "S"` (the API says `"metal": "Gold"` or `"Silver"`). A database written with an earlier schema is upgraded once when the API starts (recorded in the `meta` collection); schema 4 moves `metal` to `c` and splits old one-mode payments into cash, fine and rate cut, and schema 5 rewrites names with only each word's first letter capital. Restoring an older backup upgrades its records the same way.

Application record deletion is a soft delete: the MongoDB document stays present with `is_delete: true`, deletion time and actor information. Ordinary lists exclude deleted records. Deleting or editing a posted record reverses its stock, balance and metal stock movements in the same transaction, so invoice balances and inventory stay consistent; an invoice with payments against it waits until those payments change. Audit history retains snapshots and field changes without password hashes, session tokens or credentials. Audit logs are company-scoped; they are not a tamper-proof external archive.

## Configuration

See `.env.example` for every variable. In particular:

| Variable | Purpose |
| --- | --- |
| `API_ADDR` | Go listener; local default `127.0.0.1:8080` |
| `APP_ORIGIN` | Comma-separated browser origins allowed to change data; local default `http://localhost:5173`. A `localhost` origin also admits the same address on `127.0.0.1`. |
| `QDRANT_URL`, `QDRANT_API_KEY`, `QDRANT_COLLECTION` | Qdrant for search; default `http://127.0.0.1:6333`, no key, collection `annexprime_records` |
| `MONGODB_URI` | Replica-set connection; local default uses `127.0.0.1:27018` and `directConnection=true` |
| `MONGODB_DATABASE` | The business database (production); default `annexprime` |
| `DEV_MONGODB_DATABASE`, `DEV_QDRANT_COLLECTION`, `DEV_BACKUP_DIR` | What development uses instead of the database, search collection and backups; default `annexprime_dev`, `annexprime_dev_records`, `data/backups-dev` |
| `REDIS_ADDR`, `REDIS_PASSWORD` | Authenticated session/rate-limit store |
| `COOKIE_SECURE` | Set to `true` behind production HTTPS |
| `APP_ENV` | Set to `production` to enable deployment configuration checks |
| `SMTP_HOST`, `SMTP_PORT`, `SMTP_USER`, `SMTP_PASSWORD`, `SMTP_FROM` | Email for verification codes (587 STARTTLS or 465 TLS; Gmail needs an app password). Required in production, which refuses to start with `SMTP_USER` but no password |
| `UPLOAD_DIR`, `BACKUP_DIR` | Uploads (images and files) and backups; default `uploads` at the project root and `data/backups` under `backend` (not committed) |
| `FILES_DIR` | Where earlier versions kept files (default `data/files` under `backend`); read once to move them into `UPLOAD_DIR` |
| `STATIC_DIR`, `TLS_CERT`, `TLS_KEY` | Production: the built frontend the API serves, and its HTTPS certificate and key (the production scripts set them) |
| `TRUSTED_PROXIES` | Reverse proxies whose forwarded browser address the API trusts for rate limits (Caddy's network in `compose.production.yaml`) |

If using a different browser port or hostname, update `APP_ORIGIN` and restart the API. Vite refuses to start when its port is busy instead of moving to another port, because the API would reject the new origin. Never put secrets in the frontend environment or commit `.env` files.

## Checks

```powershell
cd 'F:\Annex Prime\frontend'
npm run check
npm run build
cd '..\backend'
go test ./...
go vet ./...
go run ../scripts/check-services.go
```

The service check reports connectivity without printing credentials. The backend integration tests require the running local services and use an isolated test database; see their skip message for the opt-in variable.

## Deployment scope

This repository provides a working application and security controls, not a completed security certification or an assurance of legal/accounting compliance. `compose.production.yaml` covers HTTPS, a same-origin reverse proxy, MongoDB, Redis and Qdrant with passwords on a private network; still plan backups with restore testing (copy them off the server), operational monitoring and an independent security review. Do not publish the development `compose.yaml` as a production database deployment.

The API uses company-scoped queries, server-checked roles, bcrypt password hashing, random Redis-backed sessions in HTTP-only SameSite cookies, CSRF tokens, origin checks, request size/time limits and rate limiting. Every page uses the API; there is no browser-only demo.

The shadcn-svelte configuration and UI components were generated using its CLI. They are committed as source under `frontend/src/lib/components/ui` and can be extended with `npx shadcn-svelte@latest add <component>`. With npm 12, if its internal installer rejects an `allow-scripts` option, use the CLI's `--no-deps` flag and install the reported dependencies with `npm install`.
