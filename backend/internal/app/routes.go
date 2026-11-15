package app

import (
	"context"
	"time"

	"github.com/gin-gonic/gin"
)

// The API, one module at a time. The paths are the ones the web app and AnnexPrime Printing call; each module puts
// its guards (guard.go) on its group, so a route inherits them:
//
//	/api/health                 open
//	/api/auth/*                 sign-in, codes, M-Pins: rateLimit, riskCheck
//	/api/printer/*              AnnexPrime Printing: printerAuth, rateLimit, ownBody, ownData
//	/api/public/*               links, shops, customer care: rateLimit, publicLink
//	/api/*                      the signed-in app: authenticate, rateLimit, ownBody, watchStock, announce,
//	                            and per module permit, ownData, selfOnly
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
	r.Use(recoverPanic(), a.requestGuard, logSlow, gzipJSON)
	r.GET("/api/health", a.health)
	a.authRoutes(r)
	a.printerRoutes(r)
	a.publicRoutes(r)

	api := r.Group("/api", a.authenticate, a.rateLimit("api", 240, time.Minute), ownBody, a.watchStock, a.announce)
	a.accountRoutes(api)
	a.companyRoutes(api)
	a.recordRoutes(api)
	a.printingRoutes(api)
	a.toolRoutes(api)
	a.reminderRoutes(api)
	a.adminRoutes(api)
	a.aesRoutes(api)
	a.linkRoutes(api)
	if a.cfg.StaticDir != "" {
		r.NoRoute(a.static)
	}
	return r
}

// health: GET /api/health answers while MongoDB and Redis do.
func (a *App) health(c *gin.Context) {
	ctx, cancel := context.WithTimeout(c.Request.Context(), 2*time.Second)
	defer cancel()
	if a.mongo.Ping(ctx, nil) != nil || a.redis.Ping(ctx).Err() != nil {
		fail(c, 503, "Database services are unavailable")
		return
	}
	c.JSON(200, gin.H{"status": "ok", "message": "All services are running"})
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

// printerRoutes: AnnexPrime Printing (printer.go) signs in once here and gets a printer token, which opens
// /api/printer/* and no other API; browser sessions open nothing here. A job or layout by ID must be the computer's
// own company's (a job: this computer's own).
func (a *App) printerRoutes(r *gin.Engine) {
	r.POST("/api/printer/login", a.rateLimit("printer-login", 10, time.Minute), a.riskCheck("printer sign-in"), a.printerLogin)
	p := r.Group("/api/printer", a.printerAuth, a.rateLimit("printer", 240, time.Minute), ownBody)
	p.GET("/me", a.printerMe)
	p.POST("/logout", a.printerLogout)
	p.POST("/heartbeat", a.printerHeartbeat)
	p.GET("/events", a.printerEvents)
	p.GET("/jobs", a.printerJobs)
	job := p.Group("/jobs/:id", a.ownData(ownDeviceJob))
	job.POST("/status", a.printerJobStatus)
	job.GET("/file", a.printerJobFile)
	p.GET("/layout-types", a.listLayoutTypes)
	p.GET("/layouts", a.listPrintingLayouts)
	p.POST("/layouts", a.savePrintingLayout)
	p.POST("/layouts/restore", a.restoreLayouts)
	layout := p.Group("/layouts/:id", a.ownData(ownLayout))
	layout.GET("", a.getPrintingLayout)
	layout.PUT("", a.savePrintingLayout)
	layout.POST("/default", a.setDefaultLayout)
	layout.DELETE("", a.deletePrintingLayout)
	p.POST("/input", a.printerDeviceInput)
	p.POST("/ports", a.printerUpdatePorts)
}

// publicRoutes: pages people outside the company open, links and customer care. Nothing here reads a team session.
// Each page limits by address before it loads anything, so one visitor cannot use up a company's budget. The general
// limit is wide: every product photo is a request, and a mobile network shares one address among many people.
func (a *App) publicRoutes(r *gin.Engine) {
	open := r.Group("/api/public", a.rateLimit("public", 600, time.Minute))
	open.GET("/links/:token", a.publicLink, a.linkPage)
	open.GET("/links/:token/images/:id", a.publicLink, a.linkImage)
	open.GET("/links/:token/live", a.publicLink, a.shopLive)
	open.POST("/links/:token/sign-in", a.rateLimit("link-sign-in", 10, time.Minute), a.publicLink, a.linkSignIn)
	open.POST("/links/:token/sign-out", a.linkSignOut)
	open.GET("/links/:token/account", a.publicLink, a.linkAccount)
	open.POST("/links/:token/orders", a.rateLimit("link-order", 10, time.Minute), a.publicLink, a.placeWebOrder)
	open.GET("/orders/:track", a.trackWebOrder)
	open.GET("/shop-host", a.shopHost)
	open.POST("/care", a.rateLimit("care-new", 5, time.Minute), a.openTicket)
	open.POST("/care/check", a.rateLimit("care-check", 30, time.Minute), a.checkLink)
	open.GET("/care/:track", a.showTicket)
	open.POST("/care/:track", a.rateLimit("care-reply", 10, time.Minute), a.answerTicket)
}

// accountRoutes: the signed-in person, their companies (firms.go), devices and M-Pins. A company to switch to must be
// one of the account's; an M-Pin to remove, the person's own.
func (a *App) accountRoutes(api *gin.RouterGroup) {
	api.GET("/auth/me", a.me)
	api.POST("/auth/logout", a.logout)
	api.GET("/live", a.liveEvents)
	account := api.Group("/account")
	account.PATCH("", a.updateAccount)
	account.GET("/safety", a.signInSafety)
	account.POST("/password", a.rateLimit("password", 10, time.Minute), a.changePassword)
	// Two steps, one address: the password alone emails a code; the password and the code lock the account.
	account.POST("/delete", a.rateLimit("password", 10, time.Minute), byPart(a.deleteCode, part{key: "code", handle: a.deleteAccount}))
	api.GET("/firms", a.listFirms)
	api.POST("/firms", a.rateLimit("firms", 10, time.Hour), a.createFirm)
	api.POST("/firms/:id/switch", a.rateLimit("firm-switch", 30, time.Minute), a.ownData(ownFirm), a.switchFirm)
	devices := api.Group("/devices")
	devices.GET("", a.listDevices)
	devices.DELETE("/:id", a.removeDevice) // the person's own sessions only (sessionsOf)
	// {} emails the code; {code} makes this device the main one.
	devices.POST("/main", a.rateLimit("main-device", 10, time.Minute), byPart(a.mainDeviceCode, part{key: "code", handle: a.setMainDevice}))
	devices.POST("/mpin", a.rateLimit("password", 10, time.Minute), a.setPin)
	devices.DELETE("/pins/:id", a.ownData(ownPin), a.removePin)
}

// companyRoutes: the company is one thing changed in parts, each by its key: {details}, {print}, {printRoutes},
// {settings}, {templates}, {processTypes}.
func (a *App) companyRoutes(api *gin.RouterGroup) {
	api.PATCH("/company", byPart(nil, part{key: "details", inner: true, handle: a.updateCompany}, part{key: "print", inner: true, handle: a.updatePrint},
		part{key: "printRoutes", inner: true, handle: a.updatePrintRoutes}, part{key: "settings", inner: true, handle: a.updateSettings},
		part{key: "templates", handle: a.saveWorkTemplates}, part{key: "processTypes", handle: a.saveProcessTypes}))
}

// recordRoutes: every kind of record (/records/:kind) and settlements. The role must be allowed the kind (permit),
// and a record by ID must be the company's (ownData), before any handler runs.
func (a *App) recordRoutes(api *gin.RouterGroup) {
	kind := api.Group("/records/:kind", permit(""))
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
	settlements := api.Group("/settlements")
	settlements.GET("", a.listSettlements)
	settlements.GET("/:id", a.ownData(ownSettle), a.getSettlement)
	settlements.DELETE("/:id", a.ownData(ownSettle), a.undoSettlement)
}

// printingRoutes: printing (printing.go) from the web app: the company's computers running AnnexPrime Printing, its
// print jobs, its layouts and the COM ports of those computers. The app itself never uses these; it has
// /api/printer/* with its own token.
func (a *App) printingRoutes(api *gin.RouterGroup) {
	p := api.Group("/printing")
	p.GET("/devices", a.listPrintingDevices)
	device := p.Group("/devices/:id", a.ownData(ownPrinter))
	device.POST("/default", a.setDefaultPrintingDevice)
	device.DELETE("", a.deletePrintingDevice)
	device.POST("/port", a.controlDevicePort)
	device.GET("/ports", a.getDevicePorts)
	p.GET("/input/stream", a.deviceInputStream)
	p.POST("/input", a.sendDeviceInput)
	p.POST("/jobs", a.rateLimit("print-jobs", 120, time.Minute), a.submitPrintJob)
	p.GET("/jobs", a.listPrintJobs)
	p.GET("/layout-types", a.listLayoutTypes)
	p.GET("/layouts", a.listPrintingLayouts)
	p.POST("/layouts", a.savePrintingLayout)
	p.POST("/layouts/restore", a.restoreLayouts)
	p.POST("/layouts/:id/default", a.ownData(ownLayout), a.setDefaultLayout)
	p.DELETE("/layouts/:id", a.ownData(ownLayout), a.deletePrintingLayout)
}

// toolRoutes: scanning, search, AnnexPrime AI and images. An image's own query names the company (images.go), so
// photos, of which a page loads many, cost one read each.
func (a *App) toolRoutes(api *gin.RouterGroup) {
	api.GET("/scan/:channel/events", a.scanEvents)
	api.POST("/scan/:channel", a.sendScan)
	api.GET("/search", a.searchRecords)
	api.GET("/products/search", func(c *gin.Context) { c.Request.URL.RawQuery += "&kind=products"; a.searchRecords(c) })
	// AnnexPrime AI (ai.go): worked out here from the company's bills; reorders become purchase orders.
	ai := api.Group("/ai", a.rateLimit("ai", 30, time.Minute))
	ai.GET("", a.aiInsights)
	ai.GET("/reorder", a.aiReorder)
	ai.POST("/reorder", a.rateLimit("ai-send", 20, 10*time.Minute), a.aiSendReorder)
	// Unfinished works' expected days, learned from the company's finished works (workdue.go).
	ai.GET("/works", a.aiWorks)
	api.POST("/images", a.uploadImage)
	api.GET("/images/:id", a.getImage)
}

// reminderRoutes: Annex Reminder (reminders.go).
func (a *App) reminderRoutes(api *gin.RouterGroup) {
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
	team := api.Group("/team")
	team.GET("", a.listTeam)
	team.POST("", a.createUser)
	team.PATCH("/:id", a.ownData(ownTeam), selfOnly("id"), a.updateUser)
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
	api.POST("/aes/matches", a.decideMatch)
	api.GET("/notices", a.listNotices)
	api.POST("/notices/read", a.readNotices)
}

// linkRoutes: shopping and customer links, the web orders they bring and customer care (links.go, care.go).
func (a *App) linkRoutes(api *gin.RouterGroup) {
	links := api.Group("/links")
	links.GET("", a.listLinks)
	links.POST("", a.createLink)
	// {active} pauses or resumes a link and {newAddress: true} moves it; any other body edits it.
	links.PATCH("/:id", a.ownData(ownLink), byPart(a.updateLink, part{key: "active", handle: a.setLinkState}, part{key: "newAddress", handle: a.setLinkState}))
	links.DELETE("/:id", a.ownData(ownLink), a.deleteLink)
	api.GET("/web-orders", a.listWebOrders)
	// {accept: {customerId, touches}} makes an order of it; {reject: {reason}} turns it down.
	api.POST("/web-orders/:id", a.ownData(ownWebOrder), byPart(nil, part{key: "accept", inner: true, handle: a.acceptWebOrder}, part{key: "reject", inner: true, handle: a.rejectWebOrder}))
	api.GET("/care", a.listTickets)
	api.GET("/care/safety", a.safetyReport)
	// {status} moves a report along; {text} answers it.
	api.PATCH("/care/:id", a.ownData(ownTicket), byPart(a.setTicketStatus, part{key: "text", handle: a.replyTicket}))
}
