package app

import (
	"sync"
	"time"
)

const hotShards = 64

type hotShard struct {
	mu sync.RWMutex
	m  map[string]hotEntry
}

// hotCache keeps a copy for a moment of what nearly every signed-in request reads from Redis or DB:
// the signed-in person (activeUser), company settings (readCompany), sessions (hotSessions), blocks,
// and the company's plan (accessFor). Sharded 64-way so 10k concurrent lookups do not contend on one lock.
type hotCache struct {
	shards [hotShards]hotShard
	ttl    time.Duration
	max    int // per shard cap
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

func newHotCache() *hotCache { return newHotCacheTTL(hotTTL, hotMax) }

func newHotCacheTTL(ttl time.Duration, totalMax int) *hotCache {
	perShard := max(64, totalMax/hotShards+1)
	h := &hotCache{ttl: ttl, max: perShard}
	for i := range h.shards {
		h.shards[i].m = map[string]hotEntry{}
	}
	return h
}

func hotShardIdx(key string) int {
	var h uint64 = 14695981039346656037
	for i := 0; i < len(key); i++ {
		h ^= uint64(key[i])
		h *= 1099511628211
	}
	return int(h & (hotShards - 1))
}

func (h *hotCache) get(key string) ([]byte, bool) {
	s := &h.shards[hotShardIdx(key)]
	s.mu.RLock()
	e, ok := s.m[key]
	s.mu.RUnlock()
	if !ok || time.Now().After(e.until) {
		return nil, false
	}
	return e.raw, true
}

func (h *hotCache) put(key string, raw []byte) {
	now := time.Now()
	s := &h.shards[hotShardIdx(key)]
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.m) >= h.max {
		for k, e := range s.m {
			if now.After(e.until) {
				delete(s.m, k)
			}
		}
		if len(s.m) >= h.max {
			clear(s.m)
		}
	}
	s.m[key] = hotEntry{raw: raw, until: now.Add(h.ttl)}
}

func (h *hotCache) forget(keys ...string) {
	for _, k := range keys {
		s := &h.shards[hotShardIdx(k)]
		s.mu.Lock()
		delete(s.m, k)
		s.mu.Unlock()
	}
}

func (h *hotCache) clear() {
	for i := range h.shards {
		s := &h.shards[i]
		s.mu.Lock()
		clear(s.m)
		s.mu.Unlock()
	}
}
