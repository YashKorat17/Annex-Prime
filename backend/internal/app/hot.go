package app

import (
	"sync"
	"time"
)

// hotCache keeps a copy for a moment of what nearly every signed-in request reads from Redis: the signed-in person
// (activeUser) and the company's plan (accessFor). Under load that spares Redis two of its four or five calls a request,
// and the request their round trips. Every change that forgets the Redis copy forgets this one too (forgetUser,
// accessChanged, forgetAllAccess); the short life covers a change made by another API process, which this one cannot
// hear. It holds the bytes as Redis does, so each request decodes its own copy and none shares a slice with another.
type hotCache struct {
	mu  sync.RWMutex
	m   map[string]hotEntry
	ttl time.Duration
	max int
}

type hotEntry struct {
	raw   []byte
	until time.Time
}

// hotTTL is how long a copy lasts; hotMax how many one cache holds before it starts again.
const (
	hotTTL = 10 * time.Second
	hotMax = 100000
)

func newHotCache() *hotCache { return &hotCache{m: map[string]hotEntry{}, ttl: hotTTL, max: hotMax} }

func (h *hotCache) get(key string) ([]byte, bool) {
	h.mu.RLock()
	e, ok := h.m[key]
	h.mu.RUnlock()
	if !ok || time.Now().After(e.until) {
		return nil, false
	}
	return e.raw, true
}

func (h *hotCache) put(key string, raw []byte) {
	now := time.Now()
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.m) >= h.max {
		for k, e := range h.m {
			if now.After(e.until) {
				delete(h.m, k)
			}
		}
		if len(h.m) >= h.max {
			clear(h.m)
		}
	}
	h.m[key] = hotEntry{raw: raw, until: now.Add(h.ttl)}
}

func (h *hotCache) forget(keys ...string) {
	h.mu.Lock()
	for _, k := range keys {
		delete(h.m, k)
	}
	h.mu.Unlock()
}

func (h *hotCache) clear() {
	h.mu.Lock()
	clear(h.m)
	h.mu.Unlock()
}
