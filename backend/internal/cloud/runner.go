// Package cloud is AnnexOne Cloud's runner: the service that holds the Docker socket and runs the sites people upload
// from AnnexOne Desktop (Next.js, SvelteKit, Nuxt, Astro, Vite, any Node server, plain HTML). The AnnexOne API (app
// cloud.go) owns who may do what: accounts, one site each (root any number), limits and usage. It calls this runner on the
// private network with a shared key, and passes visitors of <slug>.<CLOUD_DOMAIN> on to it.
//
// Each site is a small VPS of its own: its files under CLOUD_DIR/sites/<id>, its build in a throwaway Node container
// (with the internet, for npm), and its server, when it has one, in a long-lived container with its own memory, CPU and
// process limits, on a network with no way out (unless root lets it out). A site reaches AnnexOne only for its company's
// public products and company details, through this runner (/_annex), with a token of its own.
package cloud

import (
	"context"
	"crypto/rand"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"log"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

// Config is the runner's settings (cmd/cloud reads them from the environment).
type Config struct {
	Addr          string // CLOUD_ADDR, where the runner listens (":7070")
	Key           string // CLOUD_KEY, shared with the AnnexOne API; every call but /_annex carries it
	Dir           string // CLOUD_DIR, the sites' files; the same path on the host and in this container (see compose)
	Docker        string // DOCKER_HOST
	NodeImage     string // CLOUD_NODE_IMAGE, what builds and runs every Node site
	Network       string // CLOUD_NETWORK, the internal network sites run on (no internet)
	EgressNetwork string // CLOUD_EGRESS_NETWORK, the network builds (and sites root lets out) reach the internet on
	AppURL        string // CLOUD_APP_URL, the AnnexOne API on the private network, for /_annex
	Self          string // CLOUD_SELF, the runner's name on Network, which sites call for /_annex
	Builds        int    // CLOUD_BUILDS, builds at once; more wait their turn
	BuildMemoryMB int    // CLOUD_BUILD_MEMORY_MB, a build's memory (a site's own memory, when larger, wins)
}

// Runner keeps every site's state in memory and in CLOUD_DIR/sites/<id>/state.json.
type Runner struct {
	cfg    Config
	docker *docker
	mu     sync.Mutex
	sites  map[string]*site
	builds chan struct{}
	tokens sync.Map // site token → site ID, for /_annex
}

type site struct {
	ID    string     `json:"id"`
	Build buildState `json:"build"`
	Run   RunConfig  `json:"run"`
	Disk  int64      `json:"disk"`
	Note  string     `json:"note,omitempty"` // why the runner stopped it (over its disk)
	mu    sync.Mutex
	stop  context.CancelFunc // ends a build that is running
}

type buildState struct {
	Ver       int       `json:"ver"`
	State     string    `json:"state"` // queued, building, built, failed
	StartedAt time.Time `json:"startedAt"`
	EndedAt   time.Time `json:"endedAt"`
	Exit      int       `json:"exit"`
	Error     string    `json:"error,omitempty"`
}

// BuildConfig is what the API sends to build an uploaded version.
type BuildConfig struct {
	Ver      int      `json:"ver"`
	Install  string   `json:"install"`
	Build    string   `json:"build"`
	Mode     string   `json:"mode"`
	Output   string   `json:"output"`
	Env      []string `json:"env"` // NAME=value; values are set at build time too (NEXT_PUBLIC_*, VITE_*)
	MemoryMB int      `json:"memoryMb"`
	CPUMilli int      `json:"cpuMilli"`
	Minutes  int      `json:"minutes"`
}

// RunConfig is how a built version runs; Running says whether it should be up.
type RunConfig struct {
	Ver      int      `json:"ver"`
	Mode     string   `json:"mode"`
	Output   string   `json:"output"`
	Start    string   `json:"start"`
	Env      []string `json:"env"`
	MemoryMB int      `json:"memoryMb"`
	CPUMilli int      `json:"cpuMilli"`
	DiskMB   int      `json:"diskMb"`
	Egress   bool     `json:"egress"`
	URL      string   `json:"url"`
	Token    string   `json:"token"`
	Running  bool     `json:"running"`
}

// Status is what GET /sites/{id} answers.
type Status struct {
	Build    buildState `json:"build"`
	Mode     string     `json:"mode"`
	Ver      int        `json:"ver"`
	Running  bool       `json:"running"`
	State    string     `json:"state"` // running, stopped, starting, crashed, none
	Restarts int        `json:"restarts"`
	Exit     int        `json:"exit"`
	OOM      bool       `json:"oom"`
	Since    time.Time  `json:"since"`
	Disk     int64      `json:"disk"`
	Note     string     `json:"note,omitempty"`
}

var siteID = regexp.MustCompile(`^[a-z0-9][a-z0-9-]{2,63}$`)

// New opens the runner: the sites kept in CLOUD_DIR, the Docker engine and the networks sites run on.
func New(cfg Config) (*Runner, error) {
	if len(cfg.Key) < 24 {
		return nil, errors.New("set CLOUD_KEY to a long random value (the same in the AnnexOne API's environment)")
	}
	d, err := newDocker(cfg.Docker)
	if err != nil {
		return nil, err
	}
	r := &Runner{cfg: cfg, docker: d, sites: map[string]*site{}, builds: make(chan struct{}, max(cfg.Builds, 1))}
	if err = os.MkdirAll(filepath.Join(cfg.Dir, "sites"), 0o755); err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	if err = d.network(ctx, cfg.Network, true); err != nil {
		return nil, fmt.Errorf("sites network %s: %w", cfg.Network, err)
	}
	if err = d.network(ctx, cfg.EgressNetwork, false); err != nil {
		return nil, fmt.Errorf("egress network %s: %w", cfg.EgressNetwork, err)
	}
	entries, _ := os.ReadDir(filepath.Join(cfg.Dir, "sites"))
	for _, e := range entries {
		raw, err := os.ReadFile(filepath.Join(cfg.Dir, "sites", e.Name(), "state.json"))
		if err != nil {
			continue
		}
		s := &site{}
		if json.Unmarshal(raw, s) != nil || s.ID != e.Name() {
			continue
		}
		// A build the runner was in the middle of when it stopped did not finish.
		if s.Build.State == "building" || s.Build.State == "queued" {
			s.Build.State, s.Build.Error, s.Build.EndedAt = "failed", "The build stopped when the server restarted. Build again.", time.Now().UTC()
		}
		r.sites[s.ID] = s
		if s.Run.Token != "" {
			r.tokens.Store(s.Run.Token, s.ID)
		}
		r.save(s)
	}
	go r.watchDisks()
	return r, nil
}

func (r *Runner) dir(id string, parts ...string) string {
	return filepath.Join(append([]string{r.cfg.Dir, "sites", id}, parts...)...)
}

func (r *Runner) src(id string, ver int) string { return r.dir(id, fmt.Sprintf("src-%d", ver)) }

// get is the site's state, made when asked for the first time.
func (r *Runner) get(id string) *site {
	r.mu.Lock()
	defer r.mu.Unlock()
	s := r.sites[id]
	if s == nil {
		s = &site{ID: id}
		r.sites[id] = s
	}
	return s
}

func (r *Runner) save(s *site) {
	raw, err := json.Marshal(s)
	if err != nil {
		return
	}
	_ = os.MkdirAll(r.dir(s.ID), 0o755)
	tmp := r.dir(s.ID, "state.json.tmp")
	if os.WriteFile(tmp, raw, 0o600) == nil {
		_ = os.Rename(tmp, r.dir(s.ID, "state.json"))
	}
}

func container(id string) string { return "annex-site-" + id }

// Handler is the runner's HTTP API and the visitors' way in.
func (r *Runner) Handler() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /health", func(w http.ResponseWriter, _ *http.Request) { w.Write([]byte("ok")) })
	mux.HandleFunc("PUT /sites/{id}/source", r.keyed(r.putSource))
	mux.HandleFunc("POST /sites/{id}/build", r.keyed(r.build))
	mux.HandleFunc("GET /sites/{id}", r.keyed(r.status))
	mux.HandleFunc("POST /sites/{id}/start", r.keyed(r.start))
	mux.HandleFunc("POST /sites/{id}/stop", r.keyed(r.stopSite))
	mux.HandleFunc("DELETE /sites/{id}", r.keyed(r.deleteSite))
	mux.HandleFunc("GET /sites/{id}/logs", r.keyed(r.logs))
	mux.HandleFunc("/proxy/{id}/{rest...}", r.keyed(r.proxy))
	mux.HandleFunc("/_annex/{rest...}", r.annex)
	return mux
}

// keyed lets a call through only with the shared key and a well-formed site ID.
func (r *Runner) keyed(next http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, req *http.Request) {
		if subtle.ConstantTimeCompare([]byte(req.Header.Get("X-Cloud-Key")), []byte(r.cfg.Key)) != 1 {
			http.Error(w, "not allowed", http.StatusForbidden)
			return
		}
		if id := req.PathValue("id"); id != "" && !siteID.MatchString(id) {
			http.Error(w, "no such site", http.StatusNotFound)
			return
		}
		next(w, req)
	}
}

func reply(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func refuse(w http.ResponseWriter, status int, msg string) {
	reply(w, status, map[string]string{"error": msg})
}

// putSource: PUT /sites/{id}/source?ver=&max= takes a zip of the project, unpacks it as version ver and answers the
// check's Report. The upload itself is kept only until it is unpacked.
func (r *Runner) putSource(w http.ResponseWriter, req *http.Request) {
	id := req.PathValue("id")
	ver, _ := strconv.Atoi(req.URL.Query().Get("ver"))
	maxBytes, _ := strconv.ParseInt(req.URL.Query().Get("max"), 10, 64)
	if ver < 1 || maxBytes < 1 {
		refuse(w, 400, "ver and max are needed")
		return
	}
	s := r.get(id)
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.Build.State == "building" || s.Build.State == "queued" {
		refuse(w, 409, "A build is running; wait for it to finish")
		return
	}
	_ = os.MkdirAll(r.dir(id), 0o755)
	zipFile := r.dir(id, fmt.Sprintf("upload-%d.zip", ver))
	f, err := os.Create(zipFile)
	if err != nil {
		refuse(w, 500, err.Error())
		return
	}
	n, err := io.Copy(f, io.LimitReader(req.Body, maxBytes+1))
	f.Close()
	defer os.Remove(zipFile)
	if err != nil {
		refuse(w, 400, "The upload broke off: "+err.Error())
		return
	}
	if n > maxBytes {
		refuse(w, 413, fmt.Sprintf("The upload is over %d MB", maxBytes>>20))
		return
	}
	dir := r.src(id, ver)
	_ = os.RemoveAll(dir)
	// Unpacked, a project may be four times its zip, within the site's disk (the API sends that as max too).
	files, bytes, skipped, err := extract(zipFile, dir, maxBytes*4)
	if err != nil {
		_ = os.RemoveAll(dir)
		reply(w, 200, Report{Errors: []string{err.Error()}, Warnings: []string{}})
		return
	}
	rep := inspect(dir, files, bytes, skipped)
	ownBy(dir, 1000, 1000)
	if raw, e := json.Marshal(rep); e == nil {
		_ = os.WriteFile(r.dir(id, fmt.Sprintf("check-%d.json", ver)), raw, 0o600)
	}
	reply(w, 200, rep)
}

// build: POST /sites/{id}/build {BuildConfig} starts the build of an uploaded version and answers at once; GET /sites/{id}
// follows it.
func (r *Runner) build(w http.ResponseWriter, req *http.Request) {
	var b BuildConfig
	if err := json.NewDecoder(io.LimitReader(req.Body, 1<<20)).Decode(&b); err != nil || b.Ver < 1 {
		refuse(w, 400, "Send the build as JSON")
		return
	}
	id := req.PathValue("id")
	if _, err := os.Stat(r.src(id, b.Ver)); err != nil {
		refuse(w, 404, "Upload the project again: this version is not on the server")
		return
	}
	s := r.get(id)
	s.mu.Lock()
	if s.Build.State == "building" || s.Build.State == "queued" {
		s.mu.Unlock()
		refuse(w, 409, "A build is already running")
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Duration(max(b.Minutes, 1))*time.Minute+30*time.Second)
	s.stop = cancel
	s.Build = buildState{Ver: b.Ver, State: "queued", StartedAt: time.Now().UTC()}
	r.save(s)
	s.mu.Unlock()
	go r.runBuild(ctx, cancel, s, b)
	reply(w, 202, r.statusOf(req.Context(), s))
}

// runBuild installs and builds in a Node container that ends with the build. Its output goes to build-<ver>.log.
func (r *Runner) runBuild(ctx context.Context, cancel context.CancelFunc, s *site, b BuildConfig) {
	defer cancel()
	finish := func(state, msg string, exit int) {
		s.mu.Lock()
		s.Build.State, s.Build.Error, s.Build.Exit, s.Build.EndedAt, s.stop = state, msg, exit, time.Now().UTC(), nil
		r.save(s)
		s.mu.Unlock()
	}
	logFile := r.dir(s.ID, fmt.Sprintf("build-%d.log", b.Ver))
	lf, err := os.Create(logFile)
	if err != nil {
		finish("failed", err.Error(), -1)
		return
	}
	defer lf.Close()
	note := func(format string, args ...any) { fmt.Fprintf(lf, "▸ "+format+"\n", args...) }
	// A plain site has nothing to install or build: it is ready as uploaded.
	if b.Install == "" && b.Build == "" {
		note("Nothing to build: the files are served as uploaded")
		finish("built", "", 0)
		return
	}
	note("Waiting for a free builder")
	select {
	case r.builds <- struct{}{}:
		defer func() { <-r.builds }()
	case <-ctx.Done():
		finish("failed", "Waited too long for a free builder. Build again.", -1)
		return
	}
	s.mu.Lock()
	s.Build.State = "building"
	r.save(s)
	s.mu.Unlock()
	steps := []string{"set -e"}
	if b.Install != "" {
		steps = append(steps, "echo '▸ "+b.Install+"'", b.Install)
	}
	if b.Build != "" {
		steps = append(steps, "echo '▸ "+b.Build+"'", b.Build)
	}
	mem := max(r.cfg.BuildMemoryMB, b.MemoryMB, 512)
	env := append([]string{"CI=1", "HOME=/tmp/home", "NEXT_TELEMETRY_DISABLED=1", "ASTRO_TELEMETRY_DISABLED=1", "NUXT_TELEMETRY_DISABLED=1", "COREPACK_ENABLE_DOWNLOAD_PROMPT=0", "npm_config_update_notifier=false", "npm_config_cache=/cache/npm", fmt.Sprintf("NODE_OPTIONS=--max-old-space-size=%d", mem*3/4)}, b.Env...)
	_ = os.MkdirAll(r.dir(s.ID, "cache"), 0o755)
	ownBy(r.dir(s.ID, "cache"), 1000, 1000)
	name := container(s.ID) + "-build"
	sp := spec{
		Image: r.cfg.NodeImage, Cmd: []string{"sh", "-c", strings.Join(steps, "\n")}, Env: env, WorkingDir: "/app", User: "1000:1000", Tty: true,
		Labels: map[string]string{"annexone.cloud": "build", "annexone.site": s.ID},
		HostConfig: hostConfig{
			Binds:  []string{r.src(s.ID, b.Ver) + ":/app", r.dir(s.ID, "cache") + ":/cache"},
			Memory: int64(mem) << 20, MemorySwap: int64(mem) << 20, NanoCPUs: int64(max(b.CPUMilli, 1000)) * 1_000_000, PidsLimit: 1024,
			CapDrop: []string{"ALL"}, SecurityOpt: []string{"no-new-privileges"}, NetworkMode: r.cfg.EgressNetwork, Init: true,
			RestartPolicy: restartPolicy{Name: "no"}, LogConfig: logConfig{Type: "json-file", Config: map[string]string{"max-size": "5m"}},
			Tmpfs: map[string]string{"/tmp": "rw,exec,size=512m"},
		},
	}
	note("Building version %d with %s (%d MB memory)", b.Ver, r.cfg.NodeImage, mem)
	cid, err := r.docker.create(ctx, name, sp)
	if err != nil {
		note("Could not make the builder: %v", err)
		finish("failed", "The builder could not start: "+err.Error(), -1)
		return
	}
	defer r.docker.remove(context.Background(), cid)
	if err = r.docker.start(ctx, cid); err != nil {
		finish("failed", "The builder could not start: "+err.Error(), -1)
		return
	}
	// The log is copied as the build goes, up to 2 MB (a build that prints more keeps its first 2 MB).
	if rc, e := r.docker.logs(ctx, cid, true, 0); e == nil {
		go func() {
			defer rc.Close()
			_, _ = io.Copy(lf, io.LimitReader(rc, 2<<20))
		}()
	}
	code, err := r.docker.wait(ctx, cid)
	if ctx.Err() != nil {
		_ = r.docker.kill(context.Background(), cid)
		time.Sleep(time.Second)
		note("Stopped: the build took longer than %d minutes", b.Minutes)
		finish("failed", fmt.Sprintf("The build took longer than %d minutes, this site's limit.", b.Minutes), -1)
		return
	}
	time.Sleep(500 * time.Millisecond) // the last lines of the log
	if st, _, e := r.docker.inspect(context.Background(), cid); e == nil && st.OOMKilled {
		note("The build ran out of memory (%d MB)", mem)
		finish("failed", fmt.Sprintf("The build ran out of memory (%d MB).", mem), code)
		return
	}
	if err != nil || code != 0 {
		note("The build failed (exit code %d)", code)
		finish("failed", fmt.Sprintf("The build failed with exit code %d. See the build log.", code), code)
		return
	}
	if b.Mode == "static" {
		out := filepath.Join(r.src(s.ID, b.Ver), filepath.FromSlash(b.Output))
		if _, e := os.Stat(out); e != nil {
			note("The build made no %s folder", b.Output)
			finish("failed", "The build made no "+b.Output+" folder to serve.", 0)
			return
		}
		// A static site needs its packages only to build: they go, to keep its disk small.
		_ = os.RemoveAll(filepath.Join(r.src(s.ID, b.Ver), "node_modules"))
	}
	note("Built")
	finish("built", "", 0)
}

func (r *Runner) status(w http.ResponseWriter, req *http.Request) {
	reply(w, 200, r.statusOf(req.Context(), r.get(req.PathValue("id"))))
}

func (r *Runner) statusOf(ctx context.Context, s *site) Status {
	s.mu.Lock()
	st := Status{Build: s.Build, Mode: s.Run.Mode, Ver: s.Run.Ver, Running: s.Run.Running, Disk: s.Disk, Note: s.Note, State: "none"}
	s.mu.Unlock()
	switch {
	case st.Ver == 0:
	case st.Mode == "static":
		st.State = map[bool]string{true: "running", false: "stopped"}[st.Running]
	default:
		cs, restarts, err := r.docker.inspect(ctx, container(s.ID))
		switch {
		case err != nil:
			st.State = map[bool]string{true: "crashed", false: "stopped"}[st.Running]
		case cs.Running && restarts > 0 && time.Since(cs.StartedAt) < 20*time.Second:
			st.State, st.Restarts, st.Since = "starting", restarts, cs.StartedAt
		case cs.Running:
			st.State, st.Restarts, st.Since = "running", restarts, cs.StartedAt
		case cs.Status == "restarting":
			st.State, st.Restarts = "starting", restarts
		default:
			st.State, st.Exit, st.OOM, st.Restarts, st.Since = map[bool]string{true: "crashed", false: "stopped"}[st.Running], cs.ExitCode, cs.OOMKilled, restarts, cs.FinishedAt
		}
	}
	return st
}

// start: POST /sites/{id}/start {RunConfig} runs a built version: a static one is served by the runner itself, a Node one
// in its own container on the sites' network. The version before keeps running until the new one is up.
func (r *Runner) start(w http.ResponseWriter, req *http.Request) {
	var c RunConfig
	if err := json.NewDecoder(io.LimitReader(req.Body, 1<<20)).Decode(&c); err != nil || c.Ver < 1 {
		refuse(w, 400, "Send how to run the site as JSON")
		return
	}
	id := req.PathValue("id")
	if _, err := os.Stat(r.src(id, c.Ver)); err != nil {
		refuse(w, 404, "This version is not on the server; upload and build it again")
		return
	}
	s := r.get(id)
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.Build.Ver == c.Ver && s.Build.State != "built" {
		refuse(w, 409, "Build this version first")
		return
	}
	if c.Token == "" {
		c.Token = s.Run.Token
	}
	if c.Token == "" {
		c.Token = newToken()
	}
	old := s.Run
	ctx := req.Context()
	if c.Mode == "node" {
		if err := r.runContainer(ctx, id, c); err != nil {
			refuse(w, 502, "The site's server could not start: "+err.Error())
			return
		}
	} else if old.Mode == "node" {
		_ = r.docker.remove(ctx, container(id))
	}
	c.Running = true
	if old.Token != "" && old.Token != c.Token {
		r.tokens.Delete(old.Token)
	}
	r.tokens.Store(c.Token, id)
	s.Run, s.Note = c, ""
	r.save(s)
	r.prune(id, c.Ver)
	reply(w, 200, map[string]any{"token": c.Token})
}

// runContainer makes and starts the site's server container, after removing the one before.
func (r *Runner) runContainer(ctx context.Context, id string, c RunConfig) error {
	mem := max(c.MemoryMB, 128)
	env := append([]string{"PORT=3000", "HOST=0.0.0.0", "HOSTNAME=0.0.0.0", "NODE_ENV=production", "HOME=/tmp", "NEXT_TELEMETRY_DISABLED=1",
		"ANNEX_DATA_URL=http://" + r.cfg.Self + port(r.cfg.Addr) + "/_annex", "ANNEX_SITE_TOKEN=" + c.Token, "ANNEX_SITE_URL=" + c.URL,
		"ORIGIN=" + c.URL, "DATA_DIR=/data", fmt.Sprintf("NODE_OPTIONS=--max-old-space-size=%d", mem*3/4)}, c.Env...)
	// /data is the site's own folder that every version shares (its SQLite database, uploads): a new upload replaces the
	// project's files, never what the site keeps there.
	_ = os.MkdirAll(r.dir(id, "data"), 0o755)
	ownBy(r.dir(id, "data"), 1000, 1000)
	sp := spec{
		Image: r.cfg.NodeImage, Cmd: []string{"sh", "-c", "exec " + c.Start}, Env: env, WorkingDir: "/app", User: "1000:1000", Tty: true,
		Labels:       map[string]string{"annexone.cloud": "site", "annexone.site": id},
		ExposedPorts: map[string]any{"3000/tcp": map[string]any{}},
		StopTimeout:  10,
		HostConfig: hostConfig{
			Binds:  []string{r.src(id, c.Ver) + ":/app", r.dir(id, "data") + ":/data"},
			Memory: int64(mem) << 20, MemorySwap: int64(mem) << 20, NanoCPUs: int64(max(c.CPUMilli, 100)) * 1_000_000, PidsLimit: 256,
			CapDrop: []string{"ALL"}, SecurityOpt: []string{"no-new-privileges"}, NetworkMode: r.cfg.Network, Init: true,
			RestartPolicy: restartPolicy{Name: "on-failure", MaximumRetryCount: 10},
			LogConfig:     logConfig{Type: "json-file", Config: map[string]string{"max-size": "5m", "max-file": "2"}},
			Tmpfs:         map[string]string{"/tmp": "rw,exec,size=128m"},
		},
		Networking: &networking{EndpointsConfig: map[string]endpoint{r.cfg.Network: {Aliases: []string{container(id)}}}},
	}
	cid, err := r.docker.create(ctx, container(id), sp)
	if err != nil {
		return err
	}
	if c.Egress {
		if err = r.docker.connect(ctx, r.cfg.EgressNetwork, cid); err != nil {
			return err
		}
	}
	return r.docker.start(ctx, cid)
}

// prune removes uploaded versions other than the one running and the newest (a build waiting to go live).
func (r *Runner) prune(id string, keep int) {
	entries, _ := os.ReadDir(r.dir(id))
	newest := 0
	for _, e := range entries {
		if v, err := strconv.Atoi(strings.TrimPrefix(e.Name(), "src-")); err == nil && strings.HasPrefix(e.Name(), "src-") && v > newest {
			newest = v
		}
	}
	for _, e := range entries {
		name := e.Name()
		for _, prefix := range []string{"src-", "build-", "check-"} {
			v, err := strconv.Atoi(strings.TrimSuffix(strings.TrimSuffix(strings.TrimPrefix(name, prefix), ".log"), ".json"))
			if strings.HasPrefix(name, prefix) && err == nil && v != keep && v != newest {
				_ = os.RemoveAll(r.dir(id, name))
			}
		}
	}
}

func (r *Runner) stopSite(w http.ResponseWriter, req *http.Request) {
	s := r.get(req.PathValue("id"))
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.Run.Mode == "node" {
		_ = r.docker.stop(req.Context(), container(s.ID), 10)
	}
	s.Run.Running = false
	r.save(s)
	reply(w, 200, map[string]bool{"stopped": true})
}

// deleteSite stops everything of the site and removes its files for good.
func (r *Runner) deleteSite(w http.ResponseWriter, req *http.Request) {
	id := req.PathValue("id")
	s := r.get(id)
	s.mu.Lock()
	if s.stop != nil {
		s.stop()
	}
	_ = r.docker.remove(req.Context(), container(id))
	_ = r.docker.remove(req.Context(), container(id)+"-build")
	if s.Run.Token != "" {
		r.tokens.Delete(s.Run.Token)
	}
	s.mu.Unlock()
	r.mu.Lock()
	delete(r.sites, id)
	r.mu.Unlock()
	if err := os.RemoveAll(r.dir(id)); err != nil {
		refuse(w, 500, err.Error())
		return
	}
	reply(w, 200, map[string]bool{"deleted": true})
}

// logs: GET /sites/{id}/logs?kind=build|run&tail= is the build's log (of version ver, else the newest build) or the
// server's last lines.
func (r *Runner) logs(w http.ResponseWriter, req *http.Request) {
	s := r.get(req.PathValue("id"))
	tail, _ := strconv.Atoi(req.URL.Query().Get("tail"))
	tail = min(max(tail, 50), 2000)
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	if req.URL.Query().Get("kind") == "run" {
		if s.Run.Mode != "node" {
			fmt.Fprintln(w, "A static site has no server, so no server log: the runner serves its files.")
			return
		}
		rc, err := r.docker.logs(req.Context(), container(s.ID), false, tail)
		if err != nil {
			fmt.Fprintln(w, "No server log yet.")
			return
		}
		defer rc.Close()
		_, _ = io.Copy(w, io.LimitReader(rc, 4<<20))
		return
	}
	ver, _ := strconv.Atoi(req.URL.Query().Get("ver"))
	if ver < 1 {
		ver = s.Build.Ver
	}
	raw, err := os.ReadFile(r.dir(s.ID, fmt.Sprintf("build-%d.log", ver)))
	if err != nil {
		fmt.Fprintln(w, "No build log yet.")
		return
	}
	lines := strings.Split(string(raw), "\n")
	if len(lines) > tail {
		lines = lines[len(lines)-tail:]
	}
	_, _ = io.WriteString(w, strings.Join(lines, "\n"))
}

// proxy passes a visitor's request on to the site: its files, or its server. The API has already found the site by its
// address and checked its limits; X-Forwarded-* carry the visitor's own host and address.
func (r *Runner) proxy(w http.ResponseWriter, req *http.Request) {
	id := req.PathValue("id")
	s := r.get(id)
	s.mu.Lock()
	run := s.Run
	s.mu.Unlock()
	if !run.Running || run.Ver == 0 {
		sitePage(w, 503, "This site is not running", "Its owner has stopped it or is putting up a new version. Try again in a few minutes.")
		return
	}
	req.URL.Path, req.URL.RawPath = "/"+req.PathValue("rest"), ""
	if run.Mode == "static" {
		r.serveStatic(w, req, filepath.Join(r.src(id, run.Ver), filepath.FromSlash(run.Output)))
		return
	}
	target := &url.URL{Scheme: "http", Host: container(id) + ":3000"}
	p := &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.SetURL(target)
			pr.Out.Host = pr.In.Header.Get("X-Forwarded-Host")
			pr.Out.Header.Del("X-Cloud-Key")
			pr.Out.Header.Del("X-Cloud-Site")
			// Rewrite starts without the X-Forwarded-* headers; the API's are the visitor's, so they go on as they are.
			for _, h := range []string{"X-Forwarded-For", "X-Forwarded-Host", "X-Forwarded-Proto", "X-Real-Ip"} {
				if v := pr.In.Header.Values(h); len(v) > 0 {
					pr.Out.Header[h] = v
				}
			}
		},
		FlushInterval: -1,
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			log.Printf("site %s: %v", id, err)
			sitePage(w, 502, "This site is starting or has stopped", "Its server did not answer. If this lasts, its owner can see the server log in AnnexOne Desktop → Cloud.")
		},
	}
	p.ServeHTTP(w, req)
}

// serveStatic serves a built site's files: the path, path.html, path/index.html, else the site's own 404.html, else its
// index.html for a single-page app (its router takes the path).
func (r *Runner) serveStatic(w http.ResponseWriter, req *http.Request, dir string) {
	if req.Method != http.MethodGet && req.Method != http.MethodHead {
		http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
		return
	}
	root, err := os.OpenRoot(dir)
	if err != nil {
		sitePage(w, 404, "Nothing here yet", "This site has no pages.")
		return
	}
	defer root.Close()
	clean := strings.TrimPrefix(path.Clean("/"+req.URL.Path), "/")
	try := []string{clean, clean + ".html", path.Join(clean, "index.html")}
	if clean == "" {
		try = []string{"index.html"}
	}
	for _, name := range try {
		if name == "" || strings.HasPrefix(path.Base(name), ".") && name != ".well-known" {
			continue
		}
		f, err := root.Open(name)
		if err != nil {
			continue
		}
		info, err := f.Stat()
		if err != nil || info.IsDir() {
			f.Close()
			continue
		}
		if strings.Contains(name, "/assets/") || strings.HasPrefix(name, "assets/") || strings.HasPrefix(name, "_next/static/") || strings.HasPrefix(name, "_app/immutable/") {
			w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
		} else {
			w.Header().Set("Cache-Control", "public, max-age=60")
		}
		http.ServeContent(w, req, info.Name(), info.ModTime(), f)
		f.Close()
		return
	}
	for _, fallback := range []struct {
		name   string
		status int
	}{{"404.html", 404}, {"index.html", 200}} {
		if f, err := root.Open(fallback.name); err == nil {
			info, _ := f.Stat()
			w.Header().Set("Content-Type", "text/html; charset=utf-8")
			w.Header().Set("Cache-Control", "no-cache")
			w.WriteHeader(fallback.status)
			if req.Method == http.MethodGet && info != nil {
				_, _ = io.Copy(w, f)
			}
			f.Close()
			return
		}
	}
	sitePage(w, 404, "Page not found", "This site has no page at this address.")
}

// annex: /_annex/... from a site's own server, with its token, is passed to the AnnexOne API as that site (its company's
// public products and details; app cloud.go cloudFeed). Nothing else of AnnexOne is reachable from a site.
func (r *Runner) annex(w http.ResponseWriter, req *http.Request) {
	token := strings.TrimPrefix(req.Header.Get("Authorization"), "Bearer ")
	if token == "" {
		token = req.URL.Query().Get("token")
	}
	v, ok := r.tokens.Load(token)
	if !ok || token == "" {
		refuse(w, 401, "Send the site's ANNEX_SITE_TOKEN as Authorization: Bearer <token>")
		return
	}
	if req.Method != http.MethodGet && req.Method != http.MethodHead {
		refuse(w, 405, "AnnexOne's data is read only")
		return
	}
	target, err := url.Parse(r.cfg.AppURL)
	if err != nil {
		refuse(w, 502, "AnnexOne is not reachable")
		return
	}
	id := v.(string)
	rest := req.PathValue("rest")
	p := &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.SetURL(target)
			pr.Out.URL.Path = "/api/cloud/feed/" + id + "/" + rest
			pr.Out.URL.RawPath = ""
			pr.Out.Header = http.Header{"X-Cloud-Key": {r.cfg.Key}, "Accept": pr.In.Header["Accept"], "Accept-Encoding": pr.In.Header["Accept-Encoding"]}
			pr.Out.Host = target.Host
		},
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			log.Printf("site %s data: %v", id, err)
			refuse(w, 502, "AnnexOne did not answer; try again in a moment")
		},
	}
	p.ServeHTTP(w, req)
}

// watchDisks measures every site's files every ten minutes, and stops one past its disk limit until its owner makes room.
func (r *Runner) watchDisks() {
	for {
		r.mu.Lock()
		list := make([]*site, 0, len(r.sites))
		for _, s := range r.sites {
			list = append(list, s)
		}
		r.mu.Unlock()
		for _, s := range list {
			size := dirSize(r.dir(s.ID))
			s.mu.Lock()
			s.Disk = size
			if s.Run.DiskMB > 0 && size > int64(s.Run.DiskMB)<<20 && s.Run.Running {
				s.Run.Running, s.Note = false, fmt.Sprintf("Stopped: the site uses %d MB, over its %d MB of disk.", size>>20, s.Run.DiskMB)
				if s.Run.Mode == "node" {
					_ = r.docker.stop(context.Background(), container(s.ID), 10)
				}
				log.Printf("site %s: %s", s.ID, s.Note)
			}
			r.save(s)
			s.mu.Unlock()
		}
		time.Sleep(10 * time.Minute)
	}
}

func dirSize(dir string) int64 {
	var n int64
	_ = filepath.WalkDir(dir, func(_ string, d fs.DirEntry, err error) error {
		if err == nil && !d.IsDir() {
			if info, e := d.Info(); e == nil {
				n += info.Size()
			}
		}
		return nil
	})
	return n
}

// ownBy hands a folder to the containers' user (node, 1000), which builds and runs as no one with more rights.
func ownBy(dir string, uid, gid int) {
	_ = filepath.WalkDir(dir, func(p string, _ fs.DirEntry, err error) error {
		if err == nil {
			_ = os.Lchown(p, uid, gid)
		}
		return nil
	})
}

// port is the ":7070" of a listen address.
func port(addr string) string {
	if i := strings.LastIndex(addr, ":"); i >= 0 {
		return addr[i:]
	}
	return ":7070"
}

func newToken() string {
	b := make([]byte, 24)
	_, _ = rand.Read(b)
	return "ast_" + hex.EncodeToString(b)
}

// sitePage is the runner's own small page for a visitor when the site cannot answer.
func sitePage(w http.ResponseWriter, status int, title, text string) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	fmt.Fprintf(w, `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>%s</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;font:15px/1.6 system-ui,sans-serif;background:#fafafa;color:#18181b}main{max-width:28rem;padding:2rem;text-align:center}h1{font-size:1.25rem;margin:0 0 .5rem}p{color:#71717a;margin:0}small{display:block;margin-top:2rem;color:#a1a1aa}</style></head><body><main><h1>%s</h1><p>%s</p><small>AnnexOne Cloud</small></main></body></html>`, title, title, text)
}
