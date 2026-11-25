package app

import (
	"errors"
	"log"
	"net"
	"strings"

	"github.com/gin-gonic/gin"
)

// The master console: the root account's own address, master.<DOMAIN> (master.localhost without a DOMAIN). It is
// served by this same app on the same port, but the Host header makes it a different service:
//
//   - its own frontend: master.html (frontend/src/master.ts), the root console and backups, never the workspace
//   - its own API surface: signing in (the password, then a 10-digit code emailed to the root account), the session,
//     live updates, backups and /api/root/*; every other /api path is Not found there. No main device:
//     the emailed code is what proves the browser, every time it signs in
//   - its own sessions: a session made on master carries Master, works only on master, and only the root account
//     signs in there; a session from the app's own address never opens master, and the other way round
//   - /api/root/* and /api/backups/* answer only on master: on the app's own address and on shops' addresses they
//     do not exist
//
// Cookies are host-only (no Domain attribute), so a browser never sends one address's session to the other.

// masterLabel is the subdomain the master console answers on; shops cannot take it (reservedSlugs).
const masterLabel = "master"

// masterHost is the master console's host name, without a port.
func (a *App) masterHost() string {
	if a.cfg.Domain == "" {
		return masterLabel + ".localhost"
	}
	return masterLabel + "." + a.cfg.Domain
}

// bareHost is host without its port, lowercased.
func bareHost(host string) string {
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	return strings.ToLower(strings.TrimSuffix(host, "."))
}

// onMaster says whether the request came to the master console's address.
func (a *App) onMaster(c *gin.Context) bool { return bareHost(c.Request.Host) == a.masterHost() }

// onMart says whether the request came to AnnexMart's own address (martpublic.go): public pages only, no sessions.
func (a *App) onMart(c *gin.Context) bool { return bareHost(c.Request.Host) == a.cfg.MartDomain }

// martAPI is every API path AnnexMart's address answers: the public AnnexMart API, the status and the site's flags.
// Nobody signs in there (signing in and registering are the app's own, at DOMAIN), so no session API is open.
func martAPI(method, p string) bool {
	if method != "GET" && method != "HEAD" {
		return false
	}
	return p == "/api/status" || p == "/api/public/site" || p == "/api/public/mart" || strings.HasPrefix(p, "/api/public/mart/")
}

// masterAPI is every API path the master console has; the rest of the API is not there.
func masterAPI(method, p string) bool {
	switch {
	case p == "/api/status", p == "/api/auth/me", p == "/api/live":
		return method == "GET"
	// The installers the public site offers: the root console's Printing app tab lists and downloads them here, beside
	// uploading and deleting them (/api/root/downloads). Without this the tab answered "Not found".
	case p == "/api/public/downloads", strings.HasPrefix(p, "/api/public/downloads/"):
		return method == "GET"
	case p == "/api/auth/login", p == "/api/auth/logout":
		return method == "POST"
	case p == "/api/backups", strings.HasPrefix(p, "/api/backups/"):
		return true
	case p == "/api/root", strings.HasPrefix(p, "/api/root/"):
		return true
	}
	return false
}

// masterOnly is the API that answers on master and nowhere else.
func masterOnly(p string) bool {
	return p == "/api/root" || strings.HasPrefix(p, "/api/root/") || p == "/api/backups" || strings.HasPrefix(p, "/api/backups/")
}

// hostGate splits the two services before anything else runs. Asking master for the app's API, or the app's address
// for the root API, hears Not found, as a path that does not exist would.
func (a *App) hostGate(c *gin.Context) {
	p := c.Request.URL.Path
	if !strings.HasPrefix(p, "/api/") && p != "/api" {
		c.Next()
		return
	}
	master := a.onMaster(c)
	if a.onMart(c) && !martAPI(c.Request.Method, p) {
		fail(c, 404, "Not found")
		return
	}
	if (master && !masterAPI(c.Request.Method, p)) || (!master && masterOnly(p)) {
		fail(c, 404, "Not found")
		return
	}
	c.Next()
}

// sessionFits refuses a session on the other service's address: master sessions open master alone.
func (a *App) sessionFits(c *gin.Context, s Session) bool { return s.Master == a.onMaster(c) }

// masterCode is the master console's second sign-in step, once the password is right: without a code it emails one
// to the root account (202, Code needed) and stops; with one it lets the sign-in go on only when the code checks out.
func (a *App) masterCode(c *gin.Context, u User, code string) bool {
	ctx := c.Request.Context()
	if strings.TrimSpace(code) == "" {
		sent, err := a.newCode(ctx, "master", u.Email)
		var ce *codeError
		if errors.As(err, &ce) {
			fail(c, ce.status, ce.msg)
			return false
		}
		// No session yet: the entry is the root account's own, in the company it registered (auditChange reads both).
		c.Set("session", Session{UserID: u.ID, TenantID: u.TenantID, Master: true})
		c.Set("user", u)
		if err := a.auditChange(ctx, c, "master code sent", "users", u.ID, "A master console sign-in code was emailed for "+deviceName(c.Request.UserAgent()), nil, nil); err != nil {
			log.Printf("activity log: %v", err)
		}
		c.JSON(202, gin.H{"message": sent, "codeNeeded": true, "digits": codeDigits("master")})
		return false
	}
	if err := a.checkOTP(ctx, "master", u.Email, code); err != nil {
		var be businessError
		if errors.As(err, &be) {
			a.strike(c, strikeRootPass, "a wrong master console sign-in code")
			fail(c, 401, be.Error())
			return false
		}
		fail(c, 503, "Verification service unavailable; try again")
		return false
	}
	return true
}
