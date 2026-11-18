package app

import (
	"net"
	"strings"

	"github.com/gin-gonic/gin"
)

// The master console: the root account's own address, master.<DOMAIN> (master.localhost without a DOMAIN). It is
// served by this same app on the same port, but the Host header makes it a different service:
//
//   - its own frontend: master.html (frontend/src/master.ts), the root console and backups, never the workspace
//   - its own API surface: signing in with a password, the session, live updates, devices (to make this browser the
//     main device), categories, backups and /api/root/*; every other /api path is Not found there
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

// masterAPI is every API path the master console has; the rest of the API is not there.
func masterAPI(method, p string) bool {
	switch {
	case p == "/api/status", p == "/api/auth/me", p == "/api/live", p == "/api/categories":
		return method == "GET"
	case p == "/api/auth/login", p == "/api/auth/logout":
		return method == "POST"
	case p == "/api/devices":
		return method == "GET"
	case p == "/api/devices/main":
		return method == "POST"
	case strings.HasPrefix(p, "/api/devices/"):
		return method == "DELETE" // signing out another session of this account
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
	if (master && !masterAPI(c.Request.Method, p)) || (!master && masterOnly(p)) {
		fail(c, 404, "Not found")
		return
	}
	c.Next()
}

// sessionFits refuses a session on the other service's address: master sessions open master alone.
func (a *App) sessionFits(c *gin.Context, s Session) bool { return s.Master == a.onMaster(c) }
