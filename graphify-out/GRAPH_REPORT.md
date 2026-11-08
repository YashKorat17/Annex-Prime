# Graph Report - F:/Annex Prime  (2026-11-08)

## Corpus Check
- 227 files · ~205,870 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 2160 nodes · 5433 edges · 118 communities (103 shown, 15 thin omitted)
- Extraction: 81% EXTRACTED · 19% INFERRED · 0% AMBIGUOUS · INFERRED: 1022 edges (avg confidence: 0.79)
- Token cost: 254,504 input · 0 output

## Community Hubs (Navigation)
- Frontend Types and Helpers
- Workspace Store and Sync
- Records Pages and UI Kit
- Record CRUD and Errors
- Links and Web Orders
- Production Scripts
- Server Responses and Firms
- Auth and Sessions
- Docker Stack and README
- API Client and Company
- Models and Audit Trail
- Statistics Page
- PDF Builders
- App Shell and Routing
- Rack Clearing and Low Stock
- Settings and Validation UI
- Forecast Math Ensemble
- Ledger Posting
- Record Forms and Dialogs
- AES Invoice Exchange
- Processes and Settlement
- ERP Record Actions
- Account Deletion and Firms
- Qdrant Search Index
- AI Insight Types
- Money and Work Formatting
- Router and Live Hub
- Customer Statements CSV
- Files and Uploads
- Work and Affiliate Commission
- AI Endpoints
- AI Server Models
- AI Insights Page
- Store Paging and Names
- Record and Statement PDFs
- Link Form and Trees
- Rack Labels Printing
- TS App Config
- Marginer Editor
- M-Pin and Devices API
- Dev Dependencies
- Backup Create and Restore
- TS Node Config
- Metals Model
- Users and Reminders API
- Database Restore
- Card and Button UI
- Runtime Dependencies
- Files Page
- Test Data Import
- Server-side Validation
- shadcn Config
- Links and Devices Pages
- PWA Manifest
- Reminder Mailer
- Public Shop and Care
- Retail Page
- Menu and Permissions
- Live Events Stream
- Statement Page and Alerts
- BG-NBD Customer Model
- Public Site Entry
- Security Tests
- Package Scripts
- OTP Email Codes
- Config Loading
- Mongo Indexes
- Retail Payments
- Scan Pairing Client
- Scan Pairing Server
- Vite Icon Sprite
- TS Root Config
- Work Pricing
- Gzip Response Writer
- Line Fine Math
- Link Store Actions
- Work Templates and Billing
- Data Model Decisions
- Rack Rules
- Reorder CSV
- Separator UI
- Box Selling
- Retail Pay Types
- Brand and Vite Logos
- Hero Image
- Reorder Plan Types
- bits-ui Dep
- jspdf-autotable Dep
- jsqr Dep
- svelte-sonner Dep
- tailwind-merge Dep
- Insights Loader
- AES GSTIN Matching
- Integer Units
- Go Module

## God Nodes (most connected - your core abstractions)
1. `Record` - 124 edges
2. `fail()` - 104 edges
3. `tenant()` - 102 edges
4. `WorkspaceStore` - 93 edges
5. `ok()` - 87 edges
6. `businessError` - 81 edges
7. `dbError()` - 76 edges
8. `Svelte Logo (svelte.svg)` - 62 edges
9. `requireWrite()` - 56 edges
10. `api()` - 55 edges

## Surprising Connections (you probably didn't know these)
- `dev mongo service (127.0.0.1:27018, rs0)` --semantically_similar_to--> `mongo service (replica set with keyFile)`  [INFERRED] [semantically similar]
  compose.yaml → compose.production.yaml
- `Work module (employees, works, templates)` --references--> `WorkTemplate`  [EXTRACTED]
  README.md → frontend/src/lib/types.ts
- `Svelte + TS + Vite template` --conceptually_related_to--> `AnnexPrime (workspace for gold and silver businesses)`  [INFERRED]
  frontend/README.md → README.md
- `AnnexPrime (workspace for gold and silver businesses)` --references--> `Inter typeface (The Inter Project Authors)`  [INFERRED]
  README.md → frontend/public/fonts/OFL-Inter.txt
- `Start.ps1 development launcher` --references--> `dev mongo service (127.0.0.1:27018, rs0)`  [INFERRED]
  README.md → compose.yaml

## Import Cycles
- None detected.

## Hyperedges (group relationships)
- **Production Docker stack (app, MongoDB, Redis, Qdrant, Caddy)** — compose_production_app, compose_production_mongo, compose_production_redis, compose_production_qdrant, compose_production_caddy, compose_production_internal_network [EXTRACTED 1.00]
- **Real-time delivery through Redis server-sent events** — readme_live_updates_sse, readme_phone_scanner_pairing, compose_production_redis, readme_in_process_redis [INFERRED 0.85]
- **Transactional, non-destructive bookkeeping** — readme_reversal_edits, readme_mongodb_replica_set, readme_soft_delete_audit, readme_settlement [INFERRED 0.85]
- **Unused Vite + Svelte template assets** — frontend_public_favicon, frontend_public_icons, frontend_src_assets_svelte, frontend_src_assets_vite [INFERRED 0.85]

## Communities (118 total, 15 thin omitted)

### Community 0 - "Frontend Types and Helpers"
Cohesion: 0.02
Nodes (113): addLine(), #each(), AffRule, Audit, Bag, blankMarginer(), blankMarginLine(), businessTypes (+105 more)

### Community 1 - "Workspace Store and Sync"
Cohesion: 0.06
Nodes (14): api(), AesInvoice, AesMatch, Backup, FileMeta, Folder, normalizeSettlement(), Reminder (+6 more)

### Community 2 - "Records Pages and UI Kit"
Cohesion: 0.06
Nodes (13): Svelte Logo (svelte.svg), async(), running, upload(), fine(), employees, profit, remove() (+5 more)

### Community 3 - "Record CRUD and Errors"
Cohesion: 0.09
Nodes (44): bulkEdit, businessError, orderType(), commissionFixed(), Settings, settingsOf(), cleanMetals(), companyStock() (+36 more)

### Community 4 - "Links and Web Orders"
Cohesion: 0.09
Nodes (32): linkInput, linkSeller, linkVisitor, shopProduct, shopTouch, sharedCopy(), randomToken(), boolInt() (+24 more)

### Community 5 - "Production Scripts"
Cohesion: 0.10
Nodes (57): Ask(), Copy-DevDatabase(), Find-Mongosh(), Get-Certificate(), Get-HostIp(), Invoke-Docker(), New-Secret(), Read-EnvFile() (+49 more)

### Community 6 - "Server Responses and Firms"
Cohesion: 0.09
Nodes (21): part, boundAuditText(), App, Context, App, Context, M, M (+13 more)

### Community 7 - "Auth and Sessions"
Cohesion: 0.12
Nodes (19): canRead(), failKey(), App, Company, Context, HandlerFunc, User, requireRead() (+11 more)

### Community 8 - "Docker Stack and README"
Cohesion: 0.05
Nodes (47): dev mongo service (127.0.0.1:27018, rs0), app service (API + built frontend), app_data volume (uploads and backups), caddy service (automatic HTTPS), internal network (172.30.0.0/24), mongo service (replica set with keyFile), qdrant service (telemetry disabled), redis service (maxmemory 256mb volatile-lru) (+39 more)

### Community 9 - "API Client and Company"
Cohesion: 0.07
Nodes (34): AuthResponse, failure(), loadWorkspace(), Reply, searchRecords(), sendFile(), sessionEnded(), setAuth() (+26 more)

### Community 10 - "Models and Audit Trail"
Cohesion: 0.07
Nodes (43): AffRule, Audit, AuditChange, Backup, Comment, Company, File, Folder (+35 more)

### Community 11 - "Statistics Page"
Cohesion: 0.06
Nodes (30): bills, byGroup, byId, day, from, grams(), inPeriod, low (+22 more)

### Community 12 - "PDF Builders"
Cohesion: 0.11
Nodes (37): jspdf, lowPDF(), amount(), buildLowStockPDF(), buildMarginerPDF(), buildMetalStatementPDF(), buildRackSheetsPDF(), businessToday() (+29 more)

### Community 13 - "App Shell and Routing"
Cohesion: 0.08
Nodes (19): open(), choose(), key(), lookup(), scanned(), chosen, estimated, open() (+11 more)

### Community 14 - "Rack Clearing and Low Stock"
Cohesion: 0.11
Nodes (23): lowItem, lowNotice, stockKey, auditSnapshot(), sanitizeAuditMap(), App, Company, Context (+15 more)

### Community 15 - "Settings and Validation UI"
Cohesion: 0.09
Nodes (22): report(), head(), addImitation(), addMetal(), deleteStep(), register(), save(), saveSettings() (+14 more)

### Community 16 - "Forecast Math Ensemble"
Cohesion: 0.14
Nodes (32): ensemble, hwFit, ModelScore, TrendTest, statsOf(), choleskySolve(), cmpFloat(), croston() (+24 more)

### Community 17 - "Ledger Posting"
Cohesion: 0.17
Nodes (16): PartyBalance, rackLine, checkCounter(), App, Context, Metal, RackItem, Stock (+8 more)

### Community 18 - "Record Forms and Dialogs"
Cohesion: 0.08
Nodes (16): groups, pending, selected, shown, top, i(), money(), percent() (+8 more)

### Community 19 - "AES Invoice Exchange"
Cohesion: 0.17
Nodes (10): aesInvoice, aesJob, aesMatch, aesOnly(), App, Company, Context, M (+2 more)

### Community 20 - "Processes and Settlement"
Cohesion: 0.18
Nodes (13): processInput, nonZero(), App, Company, Context, processCode(), templateOf(), validRate() (+5 more)

### Community 21 - "ERP Record Actions"
Cohesion: 0.12
Nodes (12): sendReorder(), send(), confirmBulk(), saveBulk(), BulkEdit, ERPRecord, Kind, Marginer (+4 more)

### Community 22 - "Account Deletion and Firms"
Cohesion: 0.14
Nodes (13): Firm, dayLabel(), App, Company, Context, Time, User, passwordIs() (+5 more)

### Community 23 - "Qdrant Search Index"
Cohesion: 0.16
Nodes (13): searchIndex, sparseVector, embed(), App, Client, Context, M, Mutex (+5 more)

### Community 24 - "AI Insight Types"
Cohesion: 0.07
Nodes (27): CustomerInsight, CustomerMeasure, CustomerReport, DayValue, Demand, DemandClass, demandClasses, GroupDemand (+19 more)

### Community 25 - "Money and Work Formatting"
Cohesion: 0.09
Nodes (27): show(), value(), lines(), grams(), busy, counts, docs, error (+19 more)

### Community 26 - "Router and Live Hub"
Cohesion: 0.10
Nodes (16): liveHub, Client, Mutex, newLiveHub(), App, Client, Database, Mutex (+8 more)

### Community 27 - "Customer Statements CSV"
Cohesion: 0.11
Nodes (26): exportCSV(), buildCustomerStatement(), buildMetalStatement(), businessDate(), CustomerStatement, isDeleted(), MetalEntry, MetalStatement (+18 more)

### Community 28 - "Files and Uploads"
Cohesion: 0.17
Nodes (9): cleanFileName(), App, Context, Time, uploadRel(), videoBytes(), App, Context (+1 more)

### Community 29 - "Work and Affiliate Commission"
Cohesion: 0.14
Nodes (19): AffRule, Record, commissionName(), App, Context, pctOf(), Marginer, Company (+11 more)

### Community 30 - "AI Endpoints"
Cohesion: 0.18
Nodes (17): aiBook, dayNumber(), dayString(), dayTime(), digitsOf(), fifths(), App, Context (+9 more)

### Community 31 - "AI Server Models"
Cohesion: 0.12
Nodes (23): aiDay, aiMonth, aiRange, customerInsight, customerMeasure, customerReport, groupDemand, leadStats (+15 more)

### Community 32 - "AI Insights Page"
Cohesion: 0.08
Nodes (20): atRisk, best, briefing, confirming, customers, due, failed, forecast (+12 more)

### Community 33 - "Store Paging and Names"
Cohesion: 0.16
Nodes (13): A, partyOf(), textMatch(), emptyValue(), A, App, Context, M (+5 more)

### Community 34 - "Record and Statement PDFs"
Cohesion: 0.13
Nodes (25): buildCustomerStatementPDF(), buildRecordPDF(), buildSettlementPDF(), buildWorkStatementPDF(), exportCustomerStatementPDF(), exportRecordPDF(), exportSettlementPDF(), owedText() (+17 more)

### Community 35 - "Link Form and Trees"
Cohesion: 0.09
Nodes (19): #each(), busy, customerId, customers, error, expiresAt(), find, group (+11 more)

### Community 36 - "Rack Labels Printing"
Cohesion: 0.13
Nodes (22): announce(), held(), qtyLabel(), rackPDF(), esc(), fitNames(), getLabelSize(), keys (+14 more)

### Community 37 - "TS App Config"
Cohesion: 0.09
Nodes (22): compilerOptions, allowArbitraryExtensions, allowImportingTsExtensions, allowJs, checkJs, module, moduleDetection, noEmit (+14 more)

### Community 38 - "Marginer Editor"
Cohesion: 0.12
Nodes (14): add(), check(), copyFrom(), dropOnGroup(), dropOnLine(), duplicate(), #each(), moveGroup() (+6 more)

### Community 39 - "M-Pin and Devices API"
Cohesion: 0.19
Nodes (11): Device, MPin, deviceName(), deviceOf(), Time, asUser(), App, Context (+3 more)

### Community 40 - "Dev Dependencies"
Cohesion: 0.10
Nodes (21): devDependencies, svelte, svelte-check, @sveltejs/vite-plugin-svelte, tailwindcss, @tailwindcss/vite, @tsconfig/svelte, @types/node (+13 more)

### Community 41 - "Backup Create and Restore"
Cohesion: 0.26
Nodes (4): App, Context, Writer, Backup

### Community 42 - "TS Node Config"
Cohesion: 0.10
Nodes (19): compilerOptions, allowImportingTsExtensions, erasableSyntaxOnly, lib, module, moduleDetection, noEmit, noFallthroughCasesInSwitch (+11 more)

### Community 43 - "Metals Model"
Cohesion: 0.13
Nodes (8): Bag, Line, Metal, App, Context, fineField(), Link, metalBSON()

### Community 44 - "Users and Reminders API"
Cohesion: 0.22
Nodes (8): canWrite(), requireWrite(), App, Context, validDay(), App, Context, validRole()

### Community 45 - "Database Restore"
Cohesion: 0.19
Nodes (15): backupManifest, backupDoc(), backupSize(), docField(), eachDoc(), Time, readDocs(), readManifest() (+7 more)

### Community 47 - "Card and Button UI"
Cohesion: 0.14
Nodes (4): WithElementRef, WithoutChild, WithoutChildren, WithoutChildrenOrChild

### Community 48 - "Runtime Dependencies"
Cohesion: 0.11
Nodes (18): clsx, @fontsource-variable/inter, dependencies, clsx, @fontsource-variable/inter, @lucide/svelte, mode-watcher, qrcode (+10 more)

### Community 49 - "Files Page"
Cohesion: 0.12
Nodes (8): folderBusy, here, pathOf(), shown, shownFolders, total, trail(), words

### Community 50 - "Test Data Import"
Cohesion: 0.11
Nodes (16): catMap, customerDocs, customersRaw, dbDev, dbLegacy, estimateDocs, estimatesRaw, fs (+8 more)

### Community 51 - "Server-side Validation"
Cohesion: 0.18
Nodes (12): cleanCompany(), validEmail(), cleanBuyer(), cleanMarginers(), App, Context, Marginer, groupPath() (+4 more)

### Community 52 - "shadcn Config"
Cohesion: 0.12
Nodes (16): aliases, components, hooks, lib, ui, utils, iconLibrary, menuAccent (+8 more)

### Community 53 - "Links and Devices Pages"
Cohesion: 0.15
Nodes (10): act(), canRemove, confirm(), remove(), removePin(), savePin(), sendCode(), thisDevice (+2 more)

### Community 54 - "PWA Manifest"
Cohesion: 0.12
Nodes (15): background_color, categories, description, display, icons, id, name, orientation (+7 more)

### Community 55 - "Reminder Mailer"
Cohesion: 0.24
Nodes (12): Reminder, reminderInput, ReminderPaid, Company, Time, nextDue(), reminderLine(), reminderMailTo() (+4 more)

### Community 56 - "Public Shop and Care"
Cohesion: 0.13
Nodes (6): #each(), home, nav, shop, typed(), card()

### Community 57 - "Retail Page"
Cohesion: 0.14
Nodes (10): [], bills, buyers, found, foundBuyers, limit, q, shown (+2 more)

### Community 58 - "Menu and Permissions"
Cohesion: 0.18
Nodes (13): allowed(), apps(), hidden, menu(), MenuItem, MenuSection, moreApps, searchPages (+5 more)

### Community 60 - "Statement Page and Alerts"
Cohesion: 0.14
Nodes (8): busy, download(), exportError, fineShown, from, result, signed(), to

### Community 62 - "BG-NBD Customer Model"
Cohesion: 0.21
Nodes (9): bgnbd, gammaGamma, bgnbdLL(), fitBGNBD(), fitGammaGamma(), hyp2f1(), lgamma(), logSumExp() (+1 more)

### Community 64 - "Security Tests"
Cohesion: 0.38
Nodes (9): connectTestDB(), Client, Database, TestLinePricingMath(), TestMetalPurityBoundaries(), TestPasswordHashingSecurity(), TestTenantDataIsolation(), TestUploadedDataIntegrity() (+1 more)

### Community 65 - "Package Scripts"
Cohesion: 0.20
Nodes (9): name, private, scripts, build, check, dev, preview, type (+1 more)

### Community 66 - "OTP Email Codes"
Cohesion: 0.39
Nodes (4): App, Context, otpHash(), otpKey()

### Community 67 - "Config Loading"
Cohesion: 0.36
Nodes (7): Config, main(), env(), envYes(), LoadConfig(), loadEnvFile(), loopbackURI()

### Community 68 - "Mongo Indexes"
Cohesion: 0.39
Nodes (5): App, Context, indexModels(), uniqueIndex(), IndexModel

### Community 69 - "Retail Payments"
Cohesion: 0.54
Nodes (3): App, Context, rupees()

### Community 70 - "Scan Pairing Client"
Cohesion: 0.25
Nodes (3): PairTarget, Scan, sendScan()

### Community 71 - "Scan Pairing Server"
Cohesion: 0.43
Nodes (4): Scan, App, Context, scanKey()

### Community 72 - "Vite Icon Sprite"
Cohesion: 0.29
Nodes (7): Social Icon Sprite (icons.svg), bluesky-icon symbol, discord-icon symbol, documentation-icon symbol, github-icon symbol, social-icon symbol, x-icon symbol

### Community 73 - "TS Root Config"
Cohesion: 0.29
Nodes (6): compilerOptions, paths, files, ./src/lib, $lib, references

### Community 75 - "Gzip Response Writer"
Cohesion: 0.40
Nodes (3): gzipWriter, Writer, ResponseWriter

### Community 76 - "Line Fine Math"
Cohesion: 0.60
Nodes (5): terms, Line, lineFineMg(), lineNet(), measureOf()

### Community 79 - "Work Templates and Billing"
Cohesion: 0.33
Nodes (5): WorkTemplate, Affiliate partners (commission work entries), CGST/SGST vs IGST by party state, Retail invoice with cash counter, Work module (employees, works, templates)

### Community 80 - "Data Model Decisions"
Cohesion: 0.33
Nodes (6): API list limit 15 and merged routes, One MongoDB collection per record kind (short field names), Metal stock (company fine gold and silver), Gold | Silver switch (one metal at a time), Payments with cash, fine and fine cut rows, Title Case name storage

### Community 81 - "Rack Rules"
Cohesion: 0.70
Nodes (4): rackHolds(), rackQtyChange(), rackQtyWords(), rackRules()

### Community 83 - "Reorder CSV"
Cohesion: 0.40
Nodes (5): copyList(), orderQty(), reorderCSV(), vendorOf(), today()

### Community 87 - "Retail Pay Types"
Cohesion: 0.50
Nodes (4): RetailPay, Time, NoteCount, PayPart

### Community 88 - "Brand and Vite Logos"
Cohesion: 0.67
Nodes (3): AnnexPrime Brand Mark (brand.svg), Vite Lightning Bolt Favicon (favicon.svg), Vite Logo (vite.svg)

### Community 89 - "Hero Image"
Cohesion: 0.67
Nodes (3): hero.png (isometric layered stack illustration), Layered stack / platform layer motif, Unused Vite scaffold asset

### Community 90 - "Reorder Plan Types"
Cohesion: 0.67
Nodes (3): Insights, ReorderPlan, Metal

## Knowledge Gaps
- **384 isolated node(s):** `annexprime/backend`, `reorderSent`, `App`, `WorkTemplate`, `ProcessType` (+379 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **15 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Shopping and customer links (/s, /c, /t)` connect `Docker Stack and README` to `Links and Web Orders`?**
  _High betweenness centrality (0.417) - this node is a cross-community bridge._
- **Are the 97 inferred relationships involving `fail()` (e.g. with `.acceptWebOrder()` and `.addComment()`) actually correct?**
  _`fail()` has 97 INFERRED edges - model-reasoned connections that need verification._
- **Are the 100 inferred relationships involving `tenant()` (e.g. with `.acceptWebOrder()` and `.addComment()`) actually correct?**
  _`tenant()` has 100 INFERRED edges - model-reasoned connections that need verification._
- **Are the 85 inferred relationships involving `ok()` (e.g. with `.acceptWebOrder()` and `.addComment()`) actually correct?**
  _`ok()` has 85 INFERRED edges - model-reasoned connections that need verification._
- **What connects `annexprime/backend`, `reorderSent`, `App` to the rest of the system?**
  _384 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Frontend Types and Helpers` be split into smaller, more focused modules?**
  _Cohesion score 0.016645326504481434 - nodes in this community are weakly interconnected._
- **Should `Workspace Store and Sync` be split into smaller, more focused modules?**
  _Cohesion score 0.061621621621621624 - nodes in this community are weakly interconnected._