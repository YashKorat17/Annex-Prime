package cloud

import (
	"archive/zip"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
)

// Report is what the check of an upload found: the kind of project, how it is installed, built and started, and what
// stops it (Errors) or may (Warnings). The app shows it to the person before the Build button.
type Report struct {
	Framework string   `json:"framework"` // next, sveltekit, nuxt, astro, remix, vite, static, node
	Label     string   `json:"label"`     // the framework as people know it: "Next.js 15"
	Mode      string   `json:"mode"`      // static: the runner serves Output; node: a server process on PORT
	Install   string   `json:"install"`   // blank: nothing to install
	Build     string   `json:"build"`     // blank: nothing to build
	Start     string   `json:"start"`     // node mode only
	Output    string   `json:"output"`    // static mode: the folder served, from the project's root
	Node      string   `json:"node"`      // what the project's engines.node asks for, if anything
	Manager   string   `json:"manager"`   // npm, pnpm or yarn
	Files     int      `json:"files"`
	Bytes     int64    `json:"bytes"`
	Skipped   int      `json:"skipped"` // node_modules, .git, build output and .env files left out
	Warnings  []string `json:"warnings"`
	Errors    []string `json:"errors"`
}

// OK: nothing stops a build.
func (r Report) OK() bool { return len(r.Errors) == 0 }

// skippedDirs are never taken from an upload: dependencies and build output are made again here, history is not needed,
// and .env files hold secrets that belong in the site's own env settings.
var skippedDirs = []string{"node_modules", ".git", ".next", ".svelte-kit", ".nuxt", ".output", ".turbo", ".vercel", ".netlify", ".cache", ".parcel-cache"}

const maxFiles = 30000

// extract unpacks a zip into dir, which must be empty or missing. It takes only plain files and folders inside dir (a name
// that climbs out, an absolute one or a link is refused), at most maxBytes in all, and drops the one top folder an
// archive of a folder has, so package.json lands at dir's root.
func extract(zipFile, dir string, maxBytes int64) (files int, bytes int64, skipped int, err error) {
	zr, err := zip.OpenReader(zipFile)
	if err != nil {
		return 0, 0, 0, errors.New("the upload is not a zip archive")
	}
	defer zr.Close()
	if len(zr.File) > maxFiles {
		return 0, 0, 0, fmt.Errorf("the project has %d files; the most is %d (leave node_modules out)", len(zr.File), maxFiles)
	}
	prefix := commonTop(zr.File)
	if err = os.MkdirAll(dir, 0o755); err != nil {
		return 0, 0, 0, err
	}
	root, err := os.OpenRoot(dir)
	if err != nil {
		return 0, 0, 0, err
	}
	defer root.Close()
	for _, f := range zr.File {
		name := strings.TrimPrefix(strings.ReplaceAll(f.Name, "\\", "/"), prefix)
		name = strings.TrimPrefix(path.Clean("/"+name), "/")
		if name == "" || name == "." {
			continue
		}
		if !filepath.IsLocal(filepath.FromSlash(name)) || strings.ContainsAny(name, "\x00:") {
			return 0, 0, 0, fmt.Errorf("the archive holds a file outside the project: %q", f.Name)
		}
		parts := strings.Split(name, "/")
		if slices.ContainsFunc(parts[:len(parts)-1], func(p string) bool { return slices.Contains(skippedDirs, p) }) || slices.Contains(skippedDirs, parts[len(parts)-1]) && f.FileInfo().IsDir() || isEnvFile(parts[len(parts)-1]) {
			skipped++
			continue
		}
		mode := f.Mode()
		if mode&fs.ModeSymlink != 0 || mode&(fs.ModeDevice|fs.ModeNamedPipe|fs.ModeSocket) != 0 {
			skipped++
			continue
		}
		if f.FileInfo().IsDir() {
			if err = root.MkdirAll(name, 0o755); err != nil {
				return 0, 0, 0, err
			}
			continue
		}
		if bytes+int64(f.UncompressedSize64) > maxBytes {
			return 0, 0, 0, fmt.Errorf("the project is over its %d MB once unpacked", maxBytes>>20)
		}
		if dirName := path.Dir(name); dirName != "." {
			if err = root.MkdirAll(dirName, 0o755); err != nil {
				return 0, 0, 0, err
			}
		}
		n, e := copyOut(root, name, f, maxBytes-bytes)
		if e != nil {
			return 0, 0, 0, e
		}
		bytes += n
		files++
	}
	return files, bytes, skipped, nil
}

// copyOut writes one file of the archive; its stated size is not trusted, so at most room bytes are read.
func copyOut(root *os.Root, name string, f *zip.File, room int64) (int64, error) {
	r, err := f.Open()
	if err != nil {
		return 0, fmt.Errorf("%s: %w", name, err)
	}
	defer r.Close()
	perm := os.FileMode(0o644)
	if f.Mode()&0o111 != 0 {
		perm = 0o755
	}
	w, err := root.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, perm)
	if err != nil {
		return 0, err
	}
	n, err := io.Copy(w, io.LimitReader(r, room+1))
	if cerr := w.Close(); err == nil {
		err = cerr
	}
	if err == nil && n > room {
		err = errors.New("the project is over its size once unpacked")
	}
	return n, err
}

// commonTop is the one folder every entry is inside ("my-site/"), or "" when the files sit at the archive's root.
func commonTop(files []*zip.File) string {
	top := ""
	for _, f := range files {
		name := strings.TrimPrefix(strings.ReplaceAll(f.Name, "\\", "/"), "./")
		first, rest, found := strings.Cut(name, "/")
		if !found || (rest == "" && !f.FileInfo().IsDir()) {
			return ""
		}
		if top == "" {
			top = first
		} else if top != first {
			return ""
		}
	}
	if top == "" || slices.Contains(skippedDirs, top) {
		return ""
	}
	return top + "/"
}

func isEnvFile(name string) bool {
	return name == ".env" || strings.HasPrefix(name, ".env.") && name != ".env.example" && name != ".env.sample"
}

type packageJSON struct {
	Name            string            `json:"name"`
	Type            string            `json:"type"`
	Scripts         map[string]string `json:"scripts"`
	Dependencies    map[string]string `json:"dependencies"`
	DevDependencies map[string]string `json:"devDependencies"`
	Engines         map[string]string `json:"engines"`
	PackageManager  string            `json:"packageManager"`
}

func (p packageJSON) has(dep string) bool {
	_, a := p.Dependencies[dep]
	_, b := p.DevDependencies[dep]
	return a || b
}

func (p packageJSON) version(dep string) string {
	v := p.Dependencies[dep]
	if v == "" {
		v = p.DevDependencies[dep]
	}
	if m := regexp.MustCompile(`\d+`).FindString(v); m != "" {
		return " " + m
	}
	return ""
}

func exists(dir, name string) bool {
	_, err := os.Stat(filepath.Join(dir, filepath.FromSlash(name)))
	return err == nil
}

func readText(dir, name string) string {
	raw, err := os.ReadFile(filepath.Join(dir, filepath.FromSlash(name)))
	if err != nil || len(raw) > 1<<20 {
		return ""
	}
	return string(raw)
}

// firstFile is the first of names that the project has, or "".
func firstFile(dir string, names ...string) string {
	for _, n := range names {
		if exists(dir, n) {
			return n
		}
	}
	return ""
}

var (
	nextExport   = regexp.MustCompile(`output\s*:\s*['"]export['"]`)
	nextDistDir  = regexp.MustCompile(`distDir\s*:\s*['"]([^'"]+)['"]`)
	kitPages     = regexp.MustCompile(`pages\s*:\s*['"]([^'"]+)['"]`)
	astroOutput  = regexp.MustCompile(`output\s*:\s*['"](server|hybrid)['"]`)
	viteOutDir   = regexp.MustCompile(`outDir\s*:\s*['"]([^'"]+)['"]`)
	cleanCommand = regexp.MustCompile(`^[A-Za-z0-9 _./:=@+,\-]*$`)
)

// inspect reads an unpacked project and works out how to build and run it. It reads files only; nothing runs.
func inspect(dir string, files int, bytes int64, skipped int) Report {
	r := Report{Files: files, Bytes: bytes, Skipped: skipped, Warnings: []string{}, Errors: []string{}, Manager: "npm"}
	if skipped > 0 {
		r.Warnings = append(r.Warnings, fmt.Sprintf("%d files were left out: node_modules, .git, build output and .env files are made or set here (env values go in the site's Environment settings).", skipped))
	}
	raw := readText(dir, "package.json")
	if raw == "" {
		// A plain site: HTML, CSS and pictures served as they are.
		if exists(dir, "index.html") {
			r.Framework, r.Label, r.Mode, r.Output = "static", "Static site", "static", "."
			return r
		}
		r.Errors = append(r.Errors, "No package.json or index.html at the project's top folder. Upload the folder that holds package.json.")
		return r
	}
	var p packageJSON
	if err := json.Unmarshal([]byte(raw), &p); err != nil {
		r.Errors = append(r.Errors, "package.json is not valid JSON: "+err.Error())
		return r
	}
	r.Node = p.Engines["node"]
	// The lock file says which package manager made it; corepack (in the Node image) brings pnpm and yarn.
	switch {
	case exists(dir, "pnpm-lock.yaml") || strings.HasPrefix(p.PackageManager, "pnpm"):
		r.Manager, r.Install = "pnpm", "corepack enable --install-directory /tmp/bin && /tmp/bin/pnpm install --frozen-lockfile"
		if !exists(dir, "pnpm-lock.yaml") {
			r.Install = "corepack enable --install-directory /tmp/bin && /tmp/bin/pnpm install"
		}
	case exists(dir, "yarn.lock") || strings.HasPrefix(p.PackageManager, "yarn"):
		r.Manager, r.Install = "yarn", "corepack enable --install-directory /tmp/bin && /tmp/bin/yarn install"
	case exists(dir, "package-lock.json"):
		r.Install = "npm ci --no-audit --no-fund"
	default:
		r.Install = "npm install --no-audit --no-fund"
		r.Warnings = append(r.Warnings, "No lock file (package-lock.json): the newest matching versions of every package are installed. Upload the lock file for the same versions each build.")
	}
	if exists(dir, "bun.lockb") || exists(dir, "bun.lock") {
		r.Warnings = append(r.Warnings, "Bun lock files are not used here; npm installs the packages.")
	}
	run := func(script string) string {
		switch r.Manager {
		case "pnpm":
			return "/tmp/bin/pnpm run " + script
		case "yarn":
			return "/tmp/bin/yarn run " + script
		}
		return "npm run " + script
	}
	hasScript := func(s string) bool { return strings.TrimSpace(p.Scripts[s]) != "" }
	if hasScript("build") {
		r.Build = run("build")
	}
	needBuild := func() {
		if r.Build == "" {
			r.Errors = append(r.Errors, `package.json has no "build" script.`)
		}
	}
	switch {
	case p.has("next"):
		r.Framework, r.Label = "next", "Next.js"+p.version("next")
		needBuild()
		cfg := readText(dir, firstFile(dir, "next.config.js", "next.config.mjs", "next.config.ts", "next.config.cjs"))
		if nextExport.MatchString(cfg) {
			r.Mode, r.Output = "static", "out"
			if m := nextDistDir.FindStringSubmatch(cfg); m != nil {
				r.Output = m[1]
			}
		} else {
			// next start reads PORT; -H makes it answer on the container's network, not only inside it.
			r.Mode, r.Start = "node", "node node_modules/next/dist/bin/next start -H 0.0.0.0 -p 3000"
		}
	case p.has("@sveltejs/kit"):
		r.Framework, r.Label = "sveltekit", "SvelteKit"+p.version("@sveltejs/kit")
		needBuild()
		switch {
		case p.has("@sveltejs/adapter-node"):
			r.Mode, r.Start = "node", "node build"
		case p.has("@sveltejs/adapter-static"):
			r.Mode, r.Output = "static", "build"
			if m := kitPages.FindStringSubmatch(readText(dir, firstFile(dir, "svelte.config.js", "svelte.config.ts"))); m != nil {
				r.Output = m[1]
			}
		default:
			r.Errors = append(r.Errors, "SvelteKit needs an adapter this server runs: @sveltejs/adapter-node (a server, with your own backend) or @sveltejs/adapter-static (pages only). adapter-auto picks one for Vercel or Netlify, not for AnnexOne Cloud. Run: npm i -D @sveltejs/adapter-node and set it in svelte.config.js.")
		}
	case p.has("nuxt"):
		r.Framework, r.Label = "nuxt", "Nuxt"+p.version("nuxt")
		needBuild()
		r.Mode, r.Start = "node", "node .output/server/index.mjs"
	case p.has("astro"):
		r.Framework, r.Label = "astro", "Astro"+p.version("astro")
		needBuild()
		if p.has("@astrojs/node") && astroOutput.MatchString(readText(dir, firstFile(dir, "astro.config.mjs", "astro.config.ts", "astro.config.js"))) {
			r.Mode, r.Start = "node", "node ./dist/server/entry.mjs"
		} else {
			r.Mode, r.Output = "static", "dist"
		}
	case p.has("@remix-run/serve") || p.has("@react-router/serve"):
		r.Framework, r.Label = "remix", "Remix / React Router"
		needBuild()
		r.Mode = "node"
	case hasScript("start"):
		// Any Node server: Express, Fastify, Hono, a Svelte app with its own backend (AnnexOne Desktop's full app).
		r.Framework, r.Label, r.Mode = "node", "Node.js server", "node"
		if p.has("vite") {
			r.Label = "Vite app with a Node server"
		}
	case p.has("vite"):
		r.Framework, r.Label = "vite", "Vite"
		switch {
		case p.has("svelte"):
			r.Label = "Svelte (Vite)"
		case p.has("react"):
			r.Label = "React (Vite)"
		case p.has("vue"):
			r.Label = "Vue (Vite)"
		}
		needBuild()
		r.Mode, r.Output = "static", "dist"
		if m := viteOutDir.FindStringSubmatch(readText(dir, firstFile(dir, "vite.config.js", "vite.config.ts", "vite.config.mjs"))); m != nil {
			r.Output = m[1]
		}
	case r.Build != "":
		r.Framework, r.Label, r.Mode = "static", "Static site (built)", "static"
		r.Output = firstFile(dir, "dist", "build", "out", "public")
		if r.Output == "" {
			r.Output = "dist"
			r.Warnings = append(r.Warnings, "The build's output folder is guessed as dist.")
		}
	case exists(dir, "index.html"):
		r.Framework, r.Label, r.Mode, r.Output, r.Install = "static", "Static site", "static", ".", ""
	default:
		r.Errors = append(r.Errors, `Could not tell how to run this project: add a "start" script (a Node server) or a "build" script whose output is a folder of pages.`)
	}
	if r.Mode == "node" && r.Start == "" {
		if !hasScript("start") {
			r.Errors = append(r.Errors, `package.json has no "start" script to run the server.`)
		} else {
			// npm runs the script whichever manager installed: the run container has npm, not corepack's pnpm or yarn.
			r.Start = "npm run start"
		}
	}
	if r.Mode == "node" {
		r.Warnings = append(r.Warnings, "The server must answer on the port in the PORT variable (3000) on every address (0.0.0.0).")
	}
	for _, c := range []string{r.Output} {
		if c != "" && (!cleanCommand.MatchString(c) || !filepath.IsLocal(filepath.FromSlash(c)) && c != ".") {
			r.Errors = append(r.Errors, "The output folder "+c+" is not inside the project.")
		}
	}
	return r
}
