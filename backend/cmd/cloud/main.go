// AnnexOne Cloud's runner (backend/internal/cloud): builds and runs the sites people upload from AnnexOne Desktop. It runs
// beside the API (compose.production.yaml, service cloud) with the Docker socket, which the API never gets.
package main

import (
	"annexprime/backend/internal/cloud"
	"context"
	"log"
	"net/http"
	"os"
	"os/signal"
	"strconv"
	"syscall"
	"time"
)

func env(key, fallback string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return fallback
}

func main() {
	builds, _ := strconv.Atoi(env("CLOUD_BUILDS", "2"))
	buildMem, _ := strconv.Atoi(env("CLOUD_BUILD_MEMORY_MB", "2048"))
	cfg := cloud.Config{
		Addr: env("CLOUD_ADDR", ":7070"), Key: os.Getenv("CLOUD_KEY"), Dir: env("CLOUD_DIR", "/srv/annex-cloud"),
		Docker: env("DOCKER_HOST", "unix:///var/run/docker.sock"), NodeImage: env("CLOUD_NODE_IMAGE", "node:24-alpine"),
		Network: env("CLOUD_NETWORK", "annex-cloud-sites"), EgressNetwork: env("CLOUD_EGRESS_NETWORK", "annex-cloud-egress"),
		AppURL: env("CLOUD_APP_URL", "http://app:8080"), Self: env("CLOUD_SELF", "cloud"), Builds: builds, BuildMemoryMB: buildMem,
	}
	// Without its key the runner waits instead of failing over and over: hosting is simply off until CLOUD_KEY is set.
	if len(cfg.Key) < 24 {
		log.Print("AnnexOne Cloud is off: set CLOUD_KEY in .env (24 or more random characters) and restart")
		off := make(chan os.Signal, 1)
		signal.Notify(off, syscall.SIGINT, syscall.SIGTERM)
		<-off
		return
	}
	r, err := cloud.New(cfg)
	if err != nil {
		log.Fatal(err)
	}
	// No write timeout: a visitor's download or a site's live stream goes on as long as it needs; idle connections close.
	srv := &http.Server{Addr: cfg.Addr, Handler: r.Handler(), ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 90 * time.Second, MaxHeaderBytes: 64 << 10}
	go func() {
		log.Printf("AnnexOne Cloud runner on %s, sites in %s", cfg.Addr, cfg.Dir)
		if err := srv.ListenAndServe(); err != nil && err != http.ErrServerClosed {
			log.Fatal(err)
		}
	}()
	stop := make(chan os.Signal, 1)
	signal.Notify(stop, syscall.SIGINT, syscall.SIGTERM)
	<-stop
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_ = srv.Shutdown(ctx)
}
