package app

import (
	"strings"
	"time"

	"github.com/gin-gonic/gin"
)

// The API, one module at a time. The paths are the ones the web app, AnnexOne Desktop and Caddy call (nothing
// else is kept); each module puts its guards (guard.go) on its group, so a route inherits them:
//
//	/api/status                 open: {"status":"ok"} or {"status":"down"} (status.go)
//	/api/auth/*                 sign-in, codes, M-Pins: rateLimit, riskCheck
//	/api/desktop/*              AnnexOne Desktop: printerAuth, entitled, rateLimit, ownBody, ownData; also at
//	                            /api/printer/*, its address before 1.11
//	/api/public/*               links, shops, customer care, the site's plans and downloads (site.go): rateLimit, publicLink
//	/api/cloud/feed/*           a cloud site's server reading its company's public data, through the runner (cloud.go)
//	<slug>.<CLOUD_DOMAIN>       AnnexOne Cloud sites: every path goes to the site (hostGate, cloud.go)
//	/api/root/*                 the root console (root.go): rootOnly, rootUnlocked, its own rateLimit
//	/api/posts/*                profiles, posts, reels and stories (posts.go, reels.go, uploads.go) and follows
//	                            (follows.go), seen by every business on AnnexOne unless a profile is private
//	/api/chat/*                 messages between businesses (chat.go)
//	/api/*                      the signed-in app: authenticate, rateLimit, entitled, ownBody, watchStock, announce,
//	                            and per module permit, ownData, selfOnly
//
// blockedDevice runs before all of them: a browser or client blocked after suspicious activity (block.go) gets no
// further, the status page aside.
//
// Every reply is {message, data} (ok) or {error} (fail).
func (a *App) Router() *gin.Engine {
	gin.SetMode(gin.ReleaseMode)
	r := gin.New()
	// Uploads past this go to a temporary file: several at once must not fill the memory.
	r.MaxMultipartMemory = 8 << 20
	// Behind a reverse proxy (TRUSTED_PROXIES), sign-in rate limits use the browser's address it forwards.
	if len(a.cfg.TrustedProxies) > 0 {
		_ = r.SetTrustedProxies(a.cfg.TrustedProxies)
	} else {
		_ = r.SetTrustedProxies([]string{})
	}
	// hostGate first: master.<DOMAIN> is the root console's own service (master.go), the same port, another API.
	r.Use(recoverPanic(), a.hostGate, a.requestGuard, a.admit, a.blockedDevice, logSlow, gzipJSON)
	r.GET("/api/status", a.status)
	r.GET("/robots.txt", a.robots)
	r.GET("/sitemap.xml", a.sitemap)
	// A cloud site's server reading its company's public products and details, through the runner (cloud.go cloudFeed).
	r.GET("/api/cloud/feed/:site/*path", a.cloudFeed)
	a.authRoutes(r)
	a.desktopRoutes(r)
	a.publicRoutes(r)

	// entitled: the account's plan opens the route's feature and root has not suspended it (plans.go).
	api := r.Group("/api", a.authenticate, a.localRateLimit("api", 240, time.Minute), a.entitled, ownBody, a.watchStock, a.announce)
	a.accountRoutes(api)
	a.companyRoutes(api)
	a.recordRoutes(api)
	a.printingRoutes(api)
	a.toolRoutes(api)
	a.reminderRoutes(api)
	a.adminRoutes(api)
	a.aesRoutes(api)
	a.linkRoutes(api)
	a.paymentRoutes(api)
	a.problemRoutes(api)
	a.postRoutes(api)
	a.chatRoutes(api)
	a.rootRoutes(api)
	r.NoRoute(a.static)
	return r
}

// authRoutes: signing in, registering, codes and M-Pins. Every call that tries a password, code or M-Pin is scored
// first (risk.go): low risk goes through, medium risk solves a quick check, high risk is dropped, and five wrong tries
// lock the client, before any password is hashed.
func (a *App) authRoutes(r *gin.Engine) {
	// The M-Pin challenge (mpin.go) is asked for before every M-Pin sign-in and switch, so it has a limit of its own,
	// not the 15 sign-in calls a minute; each one is used once and lasts 90 seconds.
	r.POST("/api/auth/mpin/challenge", a.rateLimit("mpin-challenge", 60, time.Minute), a.pinChallenge)
	pub := r.Group("/api/auth", a.rateLimit("auth", 15, time.Minute))
	pub.POST("/otp", a.riskCheck("code"), a.sendOTP)
	pub.POST("/register", a.riskCheck("register"), a.register)
	pub.POST("/login", a.riskCheck("sign-in"), a.login)
	pub.POST("/reset", a.riskCheck("reset"), a.resetPassword)
	pub.GET("/mpin", a.pinStatus)
	pub.POST("/mpin", a.riskCheck("M-Pin sign-in"), a.pinLogin)
	pub.DELETE("/mpin", a.forgetPin)
}

// desktopRoutes: AnnexOne Desktop's API (printer.go, printing.go, printvars.go, desktopdata.go, cloud.go). The app signs
// in once and gets a printer token, which opens /api/desktop/* and no other API; browser sessions open nothing here. A
// job or layout by ID must be the computer's own company's (a job: this computer's own).
//
// The same routes answer at /api/printer/* (legacyDesktopAPI), where AnnexOne Desktop 1.10 and older call them, with
// the print settings 1.6 still reads. Guards name the routes once, by their /api/desktop/* form (asDesktop).
func (a *App) desktopRoutes(r *gin.Engine) {
	for _, base := range []string{desktopAPI, legacyDesktopAPI} {
		// 1. Signing in: once per computer, risk-checked; the reply holds the token once.
		r.POST(base+"/login", a.rateLimit("printer-login", 10, time.Minute), a.riskCheck("printer sign-in"), a.printerLogin)
		p := r.Group(base, a.printerAuth, a.entitled, a.rateLimit("printer", 240, time.Minute), ownBody)
		// 2. This computer: who signed it in and its plan, another of the account's companies, alive, signed out.
		p.GET("/me", a.printerMe)
		p.POST("/switch-company", a.printerSwitchCompany)
		p.POST("/heartbeat", a.printerHeartbeat)
		p.POST("/logout", a.printerLogout)
		// 3. Print jobs: the live stream that brings them, a job's file, how its printing went.
		p.GET("/events", a.printerEvents)
		job := p.Group("/jobs/:id", a.ownData(ownDeviceJob))
		job.GET("/file", a.printerJobFile)
		job.POST("/status", a.printerJobStatus)
		// 4. Layouts: their types and variables, the two built-in product labels and the company's own, which the app
		// makes for the print pages (printpages.go) and labels.
		p.GET("/layout-types", a.listLayoutTypes)
		p.GET("/layouts", a.listCompanyLayouts)
		p.POST("/layouts", a.saveLayout)
		p.PUT("/layouts/:id", a.saveLayout)
		p.DELETE("/layouts/:id", a.deleteLayout)
		// 5. Data: what each record sends a layout, as a print job of it carries it, for the designer (desktopdata.go).
		p.GET("/data", a.desktopSources)
		p.GET("/data/:kind", a.desktopRecords)
		p.GET("/data/:kind/:id", a.desktopRecordData)
		// 6. Scales, scanners and COM ports: a reading, and this computer's ports.
		p.POST("/input", a.printerDeviceInput)
		p.POST("/ports", a.printerUpdatePorts)
		// 7. AnnexOne Cloud (cloud.go): the company's site, uploaded from this computer in parts, checked, built and run.
		// An account has one site (root any number).
		cloudSiteRoutes(p, a)
		if base == legacyDesktopAPI {
			// The company's print settings, read by AnnexOne Desktop 1.6 alone.
			p.GET("/print-settings", a.printerPrintSettings)
			p.PUT("/print-settings", a.printerSavePrintSettings)
		}
	}
}

// cloudSiteRoutes: the company's AnnexOne Cloud site (cloud.go), the same for the web app (/api/cloud) and AnnexOne Desktop
// (/api/desktop/cloud). Each handler finds the site among the company's own (cloudSiteOf); changes need the owner or an admin.
func cloudSiteRoutes(g *gin.RouterGroup, a *App) {
	g.GET("/cloud", a.cloudList)
	g.POST("/cloud/sites", a.rateLimit("cloud-new", 10, time.Hour), a.cloudCreate)
	one := g.Group("/cloud/sites/:id")
	one.GET("", a.cloudGet)
	one.PATCH("", a.cloudUpdate)
	one.DELETE("", a.cloudDelete)
	// A project's zip, 8 MB a part, in order; the last part hands it to the runner's check.
	one.PUT("/upload", a.rateLimit("cloud-upload", 600, time.Hour), a.cloudUpload)
	one.POST("/build", a.rateLimit("cloud-build", 30, time.Hour), a.cloudBuild)
	one.POST("/start", a.rateLimit("cloud-run", 60, time.Hour), a.cloudStart)
	one.POST("/stop", a.rateLimit("cloud-run", 60, time.Hour), a.cloudStop)
	one.GET("/logs", a.cloudLogs)
}

// desktopAPI is where AnnexOne Desktop's API answers; legacyDesktopAPI its old address, kept for the apps installed
// before 1.11.
const desktopAPI, legacyDesktopAPI = "/api/desktop", "/api/printer"

// asDesktop writes a path or route of the old /api/printer/* as /api/desktop/*, so a guard names each route once.
func asDesktop(p string) string {
	if strings.HasPrefix(p, legacyDesktopAPI+"/") {
		return desktopAPI + p[len(legacyDesktopAPI):]
	}
	return p
}

// isDesktop: a path or route of AnnexOne Desktop's API, at either address.
func isDesktop(p string) bool { return strings.HasPrefix(asDesktop(p), desktopAPI+"/") }

// publicRoutes: pages people outside the company open: links, customer care and the public site. Nothing here reads a
// team session.
// Each page limits by address before it loads anything, so one visitor cannot use up a company's budget. The general
// limit is wide: every product photo is a request, and a mobile network shares one address among many people.
func (a *App) publicRoutes(r *gin.Engine) {
	open := r.Group("/api/public", a.rateLimit("public", 600, time.Minute))
	open.GET("/links/:token", a.publicLink, a.linkPage)
	open.GET("/links/:token/images/:id", a.publicLink, a.linkImage)
	open.GET("/links/:token/live", a.publicLink, a.shopLive)
	open.POST("/links/:token/sign-in", a.rateLimit("link-sign-in", 10, time.Minute), a.publicLink, a.linkSignIn)
	open.POST("/links/:token/sign-out", a.linkSignOut)
	// Shop accounts (shoppers.go): a buyer signs up on a shop, and signs in with way "shop".
	open.POST("/links/:token/sign-up", a.rateLimit("link-sign-up", 5, 10*time.Minute), a.publicLink, a.shopperSignUp)
	open.GET("/links/:token/account", a.publicLink, a.linkAccount)
	open.POST("/links/:token/orders", a.rateLimit("link-order", 10, time.Minute), a.publicLink, a.placeWebOrder)
	// My orders: the orders this browser placed (their tracking codes) and, signed in, the visitor's own (links.go).
	open.POST("/links/:token/my-orders", a.rateLimit("link-my-orders", 30, time.Minute), a.publicLink, a.myWebOrders)
	// Buyers' comments on a link's products (linkcomments.go).
	open.GET("/links/:token/comments/:product", a.publicLink, a.productComments)
	open.POST("/links/:token/comments/:product", a.rateLimit("link-comment", 5, 10*time.Minute), a.publicLink, a.addLinkComment)
	open.GET("/orders/:track", a.trackWebOrder)
	// Paying a web order online again, after a try failed or was left (links.go).
	open.POST("/orders/:track/pay", a.rateLimit("web-pay", 20, time.Hour), a.payWebOrder)
	// The buyer calls off an order not yet answered (links.go).
	open.POST("/orders/:track/cancel", a.rateLimit("web-cancel", 10, time.Hour), a.cancelWebOrder)
	open.GET("/shop-host", a.shopHost)
	// The public site (the app's /plans and /downloads): plans root left on, and the installers in DOWNLOAD_DIR.
	open.GET("/plans", a.sitePlans)
	open.GET("/site", a.siteInfo)
	open.GET("/downloads", a.siteDownloads)
	open.GET("/downloads/:file", a.siteDownload)
	open.POST("/care", a.rateLimit("care-new", 5, time.Minute), a.openTicket)
	open.POST("/care/check", a.rateLimit("care-check", 30, time.Minute), a.checkLink)
	open.GET("/care/:track", a.showTicket)
	// Payment links' own page, /pay/<token>, and PhonePe's word of an order (payments.go), which only makes the API ask PhonePe.
	open.GET("/pay/:token", a.rateLimit("pay-page", 120, time.Minute), a.publicPayLink)
	open.POST("/pay/:token/claim", a.rateLimit("pay-claim", 10, time.Hour), a.claimPayLink)
	open.POST("/pay/:token/phonepe", a.rateLimit("pay-try", 20, time.Hour), a.payLinkCheckout)
	open.POST("/phonepe/:scope", a.rateLimit("phonepe-hook", 120, time.Minute), a.phonePeWebhook)
	open.POST("/care/:track", a.rateLimit("care-reply", 10, time.Minute), a.answerTicket)
}

// accountRoutes: the signed-in person, their companies (firms.go), devices and M-Pins. A company to switch to must be
// one of the account's; an M-Pin to remove, the person's own.
func (a *App) accountRoutes(api *gin.RouterGroup) {
	api.GET("/auth/me", a.me)
	api.PUT("/auth/signature", a.saveSignature)
	api.POST("/auth/logout", a.logout)
	api.GET("/live", a.liveEvents)
	account := api.Group("/account")
	account.PATCH("", a.updateAccount)
	account.GET("/safety", a.signInSafety)
	// Two steps, one address: the passwords alone email a code; the passwords and the code change it.
	account.POST("/password", a.rateLimit("password", 10, time.Minute), byPart(a.passwordCode, part{key: "code", handle: a.changePassword}))
	// Two steps, one address: the password alone emails a code; the password and the code lock the account.
	account.POST("/delete", a.rateLimit("password", 10, time.Minute), byPart(a.deleteCode, part{key: "code", handle: a.deleteAccount}))
	api.GET("/firms", a.listFirms)
	api.POST("/firms", a.rateLimit("firms", 20, time.Hour), a.createFirm)
	api.POST("/firms/:id/switch", a.rateLimit("firm-switch", 30, time.Minute), a.ownData(ownFirm), a.switchFirm)
	// Two steps, as deleting the account: the password alone emails a code; the password and the code delete the company.
	// A firm's own password, and whether a company is private (privacy.go); the account's password confirms each change.
	api.GET("/firms/:id/privacy", a.ownData(ownFirm), a.firmPrivacyOf)
	api.POST("/firms/:id/password", a.rateLimit("password", 10, time.Minute), a.ownData(ownFirm), a.firmPassword)
	api.POST("/firms/:id/privacy", a.rateLimit("password", 10, time.Minute), a.ownData(ownFirm), a.firmPrivacy)
	api.POST("/firms/:id/delete", a.rateLimit("password", 10, time.Minute), a.ownData(ownFirm), byPart(a.deleteFirmCode, part{key: "code", handle: a.deleteFirm}))
	devices := api.Group("/devices")
	devices.GET("", a.listDevices)
	devices.DELETE("/:id", a.removeDevice) // the person's own sessions only (sessionsOf)
	// Every device at once ({keepThis: true} keeps this one): browsers, AnnexOne Desktop and other devices' M-Pins.
	devices.POST("/sign-out-all", a.rateLimit("sign-out-all", 10, time.Minute), a.signOutAll)
	// {} emails the code; {code} makes this device the main one.
	devices.POST("/main", a.rateLimit("main-device", 10, time.Minute), byPart(a.mainDeviceCode, part{key: "code", handle: a.setMainDevice}))
	devices.POST("/mpin", a.rateLimit("password", 10, time.Minute), a.setPin)
	devices.DELETE("/pins/:id", a.ownData(ownPin), a.removePin)
}

// companyRoutes: the company is one thing changed in parts, each by its key: {details}, {logo}, {print}, {printRoutes},
// {settings}, {templates}, {processTypes}, {rangeGroup} or {dropRangeGroup}.
func (a *App) companyRoutes(api *gin.RouterGroup) {
	api.PATCH("/company", byPart(nil, part{key: "details", inner: true, handle: a.updateCompany}, part{key: "logo", handle: a.updateLogo}, part{key: "print", inner: true, handle: a.updatePrint},
		part{key: "printRoutes", inner: true, handle: a.updatePrintRoutes}, part{key: "settings", inner: true, handle: a.updateSettings},
		part{key: "templates", handle: a.saveWorkTemplates}, part{key: "processTypes", handle: a.saveProcessTypes},
		part{key: "rangeGroup", handle: a.saveRangeGroup}, part{key: "dropRangeGroup", handle: a.saveRangeGroup}))
	// Fine of a metal's open bills and payments to its decimals, for entries made before it was kept to them (finedecimals.go).
	api.POST("/company/fine-decimals", a.rateLimit("fine-decimals", 10, time.Minute), a.roundOpenFine)
}

// recordRoutes: every kind of record (/records/:kind) and settlements. The role must be allowed the kind (permit),
// and a record by ID must be the company's (ownData), before any handler runs.
func (a *App) recordRoutes(api *gin.RouterGroup) {
	kind := api.Group("/records/:kind", a.permit(""))
	kind.GET("", a.listRecords)
	kind.POST("", a.createRecord)
	kind.PATCH("", a.bulkUpdate)
	one := kind.Group("/:id", a.ownData(ownRecord))
	one.PATCH("", a.updateRecord)
	one.DELETE("", a.archiveRecord)
	one.POST("/issue", a.issueInvoice)
	one.POST("/convert", a.convertToInvoice)
	one.POST("/stock", a.adjustStock)
	one.POST("/shift", a.shiftRack)
	one.PUT("/marginers", a.saveMarginers)
	one.PUT("/costs", a.saveEmployeeCosts)
	one.POST("/processes", a.addProcess)
	one.PUT("/processes", a.saveJob)
	one.PATCH("/processes/:pid", a.updateProcess)
	one.DELETE("/processes/:pid", a.deleteProcess)
	one.POST("/settle", a.settleParty)
	one.POST("/pay", a.payRetail)
	one.DELETE("/pay/:pid", a.unpayRetail)
	one.POST("/comments", a.addComment)
	// The record's PDF by email (sendfile.go); the app draws it, as it prints.
	one.POST("/email", a.rateLimit("record-email", 60, time.Hour), a.emailRecord)
	settlements := api.Group("/settlements")
	settlements.GET("", a.listSettlements)
	settlements.GET("/:id", a.ownData(ownSettle), a.getSettlement)
	settlements.DELETE("/:id", a.ownData(ownSettle), a.undoSettlement)
}

// printingRoutes: printing (printing.go) from the web app: the company's computers running AnnexOne Desktop, the
// print jobs sent to them and the COM ports of those computers. The app itself never uses these; it has /api/desktop/*
// with its own token.
func (a *App) printingRoutes(api *gin.RouterGroup) {
	p := api.Group("/printing")
	p.GET("/devices", a.listPrintingDevices)
	device := p.Group("/devices/:id", a.ownData(ownPrinter))
	device.POST("/default", a.setDefaultPrintingDevice)
	device.DELETE("", a.deletePrintingDevice)
	device.POST("/port", a.controlDevicePort)
	p.GET("/input/stream", a.deviceInputStream)
	p.POST("/input", a.sendDeviceInput)
	p.POST("/jobs", a.rateLimit("print-jobs", 120, time.Minute), a.submitPrintJob)
	p.GET("/layouts", a.listCompanyLayouts)
}

// toolRoutes: scanning, search, AnnexOne AI and images. An image's own query names the company (images.go), so
// photos, of which a page loads many, cost one read each.
func (a *App) toolRoutes(api *gin.RouterGroup) {
	api.GET("/scan/:channel/events", a.scanEvents)
	api.POST("/scan/:channel", a.sendScan)
	api.GET("/search", a.searchSeated, a.searchRecords)
	// AnnexOne AI (ai.go): worked out here from the company's bills; reorders become purchase orders.
	ai := api.Group("/ai", a.rateLimit("ai", 30, time.Minute), a.seated)
	ai.GET("", a.aiInsights)
	ai.GET("/reorder", a.aiReorder)
	ai.GET("/statistics", a.aiStatistics)
	// The analytics engine (intel.go): every model, gated by the data it needs, cached in Redis until the books change.
	ai.GET("/models", a.aiModels)
	ai.POST("/reorder", a.rateLimit("ai-send", 20, 10*time.Minute), a.aiSendReorder)
	// Unfinished works' expected days, learned from the company's finished works (workdue.go).
	ai.GET("/works", a.aiWorks)
	api.POST("/images", a.uploadImage)
	api.GET("/images/:id", a.getImage)
	// The company's own product categories (categories.go).
	api.GET("/categories", a.listCategories)
	api.PUT("/categories", a.saveCategories)
}

// reminderRoutes: Annex Reminder (reminders.go) and the Planner (planner.go), whose milestones keep reminders.
func (a *App) reminderRoutes(api *gin.RouterGroup) {
	planner := api.Group("/planner")
	planner.GET("", a.listPlanners)
	planner.POST("", a.savePlanner)
	plan := planner.Group("/:id", a.ownData(ownPlanner))
	plan.PATCH("", a.savePlanner)
	plan.DELETE("", a.deletePlanner)
	// {done} ticks a milestone done, or open again.
	plan.POST("/milestones/:mid", a.doneMilestone)

	reminders := api.Group("/reminders")
	reminders.GET("", a.listReminders)
	reminders.POST("", a.saveReminder)
	one := reminders.Group("/:id", a.ownData(ownReminder))
	one.PATCH("", a.saveReminder)
	one.DELETE("", a.deleteReminder)
	// {date, amountPaise, note} ticks a payment off; {undo: true} takes the last one back.
	one.POST("/paid", a.payReminder)
	one.POST("/email", a.emailReminder)
}

// adminRoutes: backups (of the whole database, root only; backup.go), the team and the activity log. A team member
// changes only their own account unless they are the owner or an admin.
func (a *App) adminRoutes(api *gin.RouterGroup) {
	backups := api.Group("/backups")
	backups.GET("", a.listBackups)
	backups.POST("", a.addBackup)
	backups.GET("/:id", a.downloadBackup)
	backups.POST("/:id/restore", a.restoreBackup)
	backups.DELETE("/:id", a.deleteBackup)
	// Installers the public site offers are put up and taken down only through the root console (/api/root/downloads),
	// behind master's emailed code and password: an /api/downloads beside it let a stolen root session publish a file.
	team := api.Group("/team")
	team.GET("", a.listTeam)
	team.POST("", a.createUser)
	team.PATCH("/:id", a.ownData(ownTeam), a.selfOnly("id"), a.updateUser)
	api.GET("/audit", a.listAudit)
	api.GET("/audit/:id", a.ownData(ownAudit), a.getAudit)
}

// aesRoutes: the Annex Ecosystem, invoices between companies (aes.go). These look across companies by design, so
// their handlers check each match themselves.
func (a *App) aesRoutes(api *gin.RouterGroup) {
	api.GET("/aes", a.listAES)
	// Find hands over a business's contact details, so scraping them stays slow: a person adds a few at a time.
	api.GET("/aes/find", a.rateLimit("aes-find", 60, time.Hour), a.findAES)
	api.GET("/aes/matches", a.listMatches)
	api.POST("/aes/added/:id", a.markAdded)
	// Accepting what arrived (aesaccept.go); taking it back takes both businesses.
	api.POST("/aes/accept/:id", a.rateLimit("aes-accept", 120, time.Minute), a.acceptAES)
	api.POST("/aes/unaccept/:id", a.rateLimit("aes-accept", 120, time.Minute), a.unacceptAES)
	api.DELETE("/aes/unaccept/:id", a.keepAccepted)
	api.POST("/aes/matches", a.decideMatch)
	api.GET("/notices", a.listNotices)
	api.POST("/notices/read", a.readNotices)
	api.POST("/notices/archive", a.archiveNotices)
}

// linkRoutes: shopping and customer links, the web orders they bring and customer care (links.go, care.go).
func (a *App) linkRoutes(api *gin.RouterGroup) {
	links := api.Group("/links")
	links.GET("", a.listLinks)
	links.POST("", a.createLink)
	// {active} pauses or resumes a link and {newAddress: true} moves it; any other body edits it.
	links.PATCH("/:id", a.ownData(ownLink), byPart(a.updateLink, part{key: "active", handle: a.setLinkState}, part{key: "newAddress", handle: a.setLinkState}))
	links.DELETE("/:id", a.ownData(ownLink), a.deleteLink)
	// The shop accounts buyers made on a shop's site, kept in the shop's own database (shopdb.go).
	links.GET("/:id/customers", a.ownData(ownLink), a.shopCustomers)
	links.GET("/:id/data", a.ownData(ownLink), a.shopSiteData)
	// The company's AnnexOne Cloud site, from the web app (cloud.go).
	cloudSiteRoutes(api, a)
	api.GET("/web-orders", a.listWebOrders)
	// Orders → Received: a link order's buyer, address and payment; Orders → Sent: orders placed on other shops (weborders.go).
	api.GET("/web-orders/of/:order", a.webOrderOf)
	api.GET("/web-orders/sent", a.sentWebOrders)
	// {accept: {customerId, touches}} makes an order of it; {reject: {reason}} turns it down.
	api.POST("/web-orders/:id", a.ownData(ownWebOrder), byPart(nil, part{key: "accept", inner: true, handle: a.acceptWebOrder}, part{key: "reject", inner: true, handle: a.rejectWebOrder}))
	// Buyers' comments on shopping links: list, reply, hide, delete (linkcomments.go).
	api.GET("/link-comments", a.listComments)
	api.PATCH("/link-comments/:id", a.answerComment)
	api.DELETE("/link-comments/:id", a.deleteComment)
	api.GET("/care", a.listTickets)
	api.GET("/care/safety", a.safetyReport)
	// {status} moves a report along; {text} answers it.
	api.PATCH("/care/:id", a.ownData(ownTicket), byPart(a.setTicketStatus, part{key: "text", handle: a.replyTicket}))
}

// problemRoutes: reports to AnnexOne from the Report a problem button on Customer care (problems.go). Anyone signed
// in reports one, a suspended account too; owners and admins read their company's, everyone else their own.
func (a *App) problemRoutes(api *gin.RouterGroup) {
	problems := api.Group("/problems")
	problems.GET("", a.listProblems)
	problems.POST("", a.rateLimit("problem-new", 5, time.Hour), a.reportProblem)
	problems.POST("/:id", a.rateLimit("problem-more", 30, time.Hour), a.ownData(ownProblem), a.addProblemMessage)
}

// rootRoutes: the root console (root.go). rootOnly lets in the root account alone, signed in on master (password and
// emailed code), in its registered company (anyone else hears Not found and gets suspicious points); every route but
// the lock itself also needs the password confirmed on this session lately (rootUnlocked; signing in counts).
func (a *App) rootRoutes(api *gin.RouterGroup) {
	gate := api.Group("/root", a.rootOnly, a.rateLimit("root", 120, time.Minute))
	gate.GET("/unlock", a.rootLockState)
	gate.POST("/unlock", a.rateLimit("root-unlock", 5, 15*time.Minute), a.unlockRoot)
	gate.DELETE("/unlock", a.lockRoot)
	root := gate.Group("", a.rootUnlocked)
	root.GET("/overview", a.rootOverview)
	root.GET("/accounts", a.rootAccounts)
	// {planId | full, free, endsAt, note} puts an account on a plan; DELETE ends it now.
	root.PUT("/accounts/:id/subscription", a.giveSubscription)
	root.DELETE("/accounts/:id/subscription", a.endSubscription)
	root.POST("/accounts/:id/suspend", a.suspendAccount)
	// Every model of AI insights for one person, an owner or a team member (aiAccess).
	root.POST("/people/:id/ai", a.aiAccess)
	// Subscription plans (root.go), not the companies' own Planner (planner.go).
	root.GET("/plans", a.listPlans)
	// Root's PhonePe gateway and bank account for plans, and the plan payments (payments.go).
	root.GET("/payments", a.rootPayments)
	root.PUT("/payments", a.saveRootPayments)
	root.POST("/plan-orders/:id", a.decidePlanOrder)
	// Each business's share of the online payments AnnexOne's gateway took, and paying them out (splits.go).
	root.GET("/settlements", a.rootSettlements)
	root.POST("/settlements/:tid", a.settle)
	root.POST("/plans", a.savePlan)
	root.PATCH("/plans/:id", a.savePlan)
	root.DELETE("/plans/:id", a.deletePlan)
	// AnnexOne Cloud (cloud.go): every company's site, its limits, stopping, starting and deleting it.
	root.GET("/cloud", a.rootCloud)
	root.PATCH("/cloud/:id", a.rootCloudLimits)
	root.POST("/cloud/:id/stop", a.rootCloudStop)
	root.POST("/cloud/:id/start", a.rootCloudStart)
	root.DELETE("/cloud/:id", a.rootCloudDelete)
	// Whether the public Plans page shows (site.go).
	root.PUT("/site", a.saveSiteFlags)
	root.GET("/problems", a.rootProblems)
	// {status} moves a report along; {text} answers it.
	root.PATCH("/problems/:id", byPart(a.setProblemStatus, part{key: "text", handle: a.answerProblem}))
	// How each person and company uses AnnexOne, and the activity logs kept on disk, a file a day (usage.go).
	root.GET("/usage", a.rootUsage)
	root.GET("/logs", a.rootLogs)
	root.GET("/logs/:day", a.rootLogFile)
	root.GET("/activity", a.rootActivityAll)
	root.GET("/blocks", a.listBlocks)
	// {forGood: true} keeps a block until it is lifted; DELETE lifts it.
	root.PATCH("/blocks/:id", a.keepBlock)
	root.DELETE("/blocks/:id", a.liftBlock)
	root.POST("/downloads", a.uploadDownload)
	root.DELETE("/downloads/:file", a.deleteDownload)
	// Every company's own data, read only (rootdata.go): its records of each kind, and its shop listings and orders.
	root.GET("/companies/:tid/data", a.rootCompanyData)
	root.GET("/companies/:tid/data/:kind", a.rootCompanyRecords)
	// The AnnexMart verified badge (annexmart.go).
	root.PUT("/companies/:tid/verified", a.setVerified)
}

// postRoutes: business profiles (posts.go): photo posts, reels and stories with captions and hashtags. A post is read by
// its company and the businesses of its network, which the handlers check themselves (canSee), as AES does; only the
// company's own are changed.
func (a *App) postRoutes(api *gin.RouterGroup) {
	posts := api.Group("/posts")
	posts.GET("/stories", a.storyRings)
	posts.GET("/profile/:tid", a.postProfile)
	posts.GET("/tags/:tag", a.tagPosts)
	posts.GET("/reels", a.reelFeed)
	posts.POST("", a.rateLimit("post-new", 60, time.Hour), a.createPost)
	// Uploads in parts (uploads.go): a 2 GB video is 128 parts, so the parts have a limit of their own.
	posts.POST("/uploads", a.rateLimit("upload-new", 120, time.Hour), a.startUpload)
	posts.PUT("/uploads/:id", a.rateLimit("upload-part", 600, time.Minute), a.putChunk)
	posts.DELETE("/uploads/:id", a.cancelUpload)
	// Following (follows.go) and the profile's own settings.
	posts.PUT("/profile", a.saveProfileSettings)
	posts.GET("/profile/:tid/follows", a.followList)
	posts.GET("/discover", a.rateLimit("discover", 120, time.Minute), a.discover)
	posts.POST("/follow/:tid", a.rateLimit("follow", 200, time.Hour), a.follow)
	posts.DELETE("/follow/:tid", a.unfollow)
	posts.DELETE("/followers/:tid", a.removeFollower)
	// AnnexMart (annexmart.go): blocks, products and contact on a profile, trending hashtags.
	posts.GET("/blocked", a.blockedList)
	posts.POST("/block/:tid", a.blockBusiness)
	posts.DELETE("/block/:tid", a.unblockBusiness)
	posts.GET("/profile/:tid/products", a.profileProducts)
	posts.GET("/profile/:tid/contact", a.rateLimit("aes-find", 60, time.Hour), a.profileContact)
	posts.GET("/trending", a.trendingTags)
	one := posts.Group("/:id")
	one.PATCH("", a.editPost)
	one.DELETE("", a.deletePost)
	one.GET("/media/:n", a.postMedia)
	one.POST("/seen", a.rateLimit("post-seen", 600, time.Minute), a.seePost)
	one.POST("/watch", a.rateLimit("post-watch", 600, time.Minute), a.watchReel)
	one.GET("/views", a.postViews)
	one.POST("/like", a.rateLimit("post-like", 300, time.Minute), a.likePost)
	one.DELETE("/like", a.likePost)
}

// chatRoutes: messages between businesses (chat.go). A conversation is the signed-in company's with the business in
// the path; the handlers check a message belongs to one of the company's conversations.
func (a *App) chatRoutes(api *gin.RouterGroup) {
	chat := api.Group("/chat")
	chat.GET("", a.listChats)
	chat.GET("/unread", a.unreadChats)
	with := chat.Group("/with/:tid")
	with.GET("", a.chatMessages)
	with.POST("", a.rateLimit("chat-send", 120, time.Minute), a.sendMessage)
	with.POST("/photo", a.rateLimit("chat-photo", 60, time.Minute), a.sendPhoto)
	with.POST("/file", a.rateLimit("chat-photo", 60, time.Minute), a.sendChatFile)
	with.POST("/read", a.rateLimit("chat-read", 300, time.Minute), a.readChat)
	msg := chat.Group("/messages/:id")
	msg.POST("/react", a.rateLimit("chat-react", 120, time.Minute), a.reactMessage)
	msg.DELETE("", a.unsendMessage)
	msg.GET("/media", a.chatMedia)
}
