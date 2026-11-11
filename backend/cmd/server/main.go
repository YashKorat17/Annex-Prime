package main

import (
	"annexprime/backend/internal/app"
	"context"
	"crypto/tls"
	"log"
	"net/http"
	"os"
	"os/signal"
	"syscall"
	"time"
)

func main() {
	cfg, err := app.LoadConfig()
	if err != nil {
		log.Fatal(err)
	}
	// Migrations and index builds run here; a database that is down still fails at once (server selection takes 8 s).
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	a, err := app.New(ctx, cfg)
	cancel()
	if err != nil {
		log.Fatal(err)
	}
	defer a.Close()
	// Headers are a session cookie and a few short values: 64 KB is ample, and caps what each connection can make the server hold.
	srv := &http.Server{Addr: cfg.Addr, Handler: a.Router(), ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 15 * time.Second, WriteTimeout: 20 * time.Second, IdleTimeout: 60 * time.Second, MaxHeaderBytes: 64 << 10,
		// The sign-in risk check reads each connection's TLS fingerprint from its Client Hello (see risk.go).
		TLSConfig: &tls.Config{MinVersion: tls.VersionTLS12, GetConfigForClient: app.NoteHello}, ConnState: app.ConnState}
	go func() {
		serve, scheme := srv.ListenAndServe, "http"
		if cfg.TLSCert != "" {
			serve, scheme = func() error { return srv.ListenAndServeTLS(cfg.TLSCert, cfg.TLSKey) }, "https"
		}
		log.Printf("AnnexPrime API listening on %s://%s", scheme, cfg.Addr)
		if cfg.StaticDir != "" {
			log.Printf("Serving the app from %s", cfg.StaticDir)
		}
		if err := serve(); err != nil && err != http.ErrServerClosed {
			log.Fatal(err)
		}
	}()
	stop := make(chan os.Signal, 1)
	signal.Notify(stop, os.Interrupt, syscall.SIGTERM)
	<-stop
	ctx, cancel = context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_ = srv.Shutdown(ctx)
}
