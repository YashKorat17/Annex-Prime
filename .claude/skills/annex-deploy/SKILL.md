---
name: annex-deploy
description: Ship an AnnexOne change — worktree, checks, throwaway test stack, VERSION bump and changelog, commit, rebase, push to main and deploy the production Docker stack on this server. Use when asked to test end to end, release, commit and push, or deploy.
---

# AnnexOne: test, release, deploy

## 1. Work in a worktree

```bash
git -C /root/Annex-Prime fetch -q
git -C /root/Annex-Prime worktree add -b <branch> /root/annex-<name> origin/main
cd /root/annex-<name>/frontend && npm ci --no-audit --no-fund
```

Other sessions edit `/root/Annex-Prime` at the same time: never deploy its working tree, never commit their files.

## 2. Checks

```bash
cd frontend && npx svelte-check --tsconfig ./tsconfig.app.json --threshold error
cd frontend && npx vite build --outDir /tmp/dist-check --emptyOutDir
cd backend && docker run --rm -v "$PWD":/src -v annex-cargo-registry:/usr/local/cargo/registry -v annex-cargo-git:/usr/local/cargo/git -v annex-rust-only-target:/src/target -w /src annex-rust-dev cargo clippy
```

The API is one Rust crate; warnings and clippy lints are errors. The `annex-rust-dev` image is the toolchain
(`annex-server` → Check says how to make it). Give a worktree its own target volume if another session builds at once.

## 3. Throwaway test stack (end to end)

- `docker build -t <name>-test -f /root/annex-<name>/Dockerfile /root/annex-<name>` (an explicit context: a `cd`
  in a compound command can build the shared checkout instead).
- A docker network; `scylladb/scylla:2026.4.0 --smp 1 --memory 1G --overprovisioned 1 --developer-mode 1` (healthy
  once `cqlsh -e 'SELECT now() FROM system.local'` answers); the app on `127.0.0.1:18090` (another port if taken) with
  `APP_ENV=development USE_REDIS=no COOKIE_SECURE=false SCYLLA_HOSTS=<scylla container>` and a fixed `MPIN_KEY`.
  On a brand-new keyspace write a throwaway product first: the first write while Scylla makes its tables can lose its
  index entries.
- Sign-up codes appear in `docker logs` ("Your AnnexOne code: NNNNNN"); register with an address on a real domain.
- Playwright (`playwright-core`, Chromium in `/root/.cache/ms-playwright`): desktop Chrome userAgent (the headless one
  is refused at sign-in), `http://localhost:<port>`, `waitUntil: 'load'` (SSE never idles), move between pages with
  `history.pushState` + `popstate` — full reloads trip the 240/min limit and block the device for 24 h.
- Stop servers with `fuser -k <port>/tcp`; never `pkill -f` from the Bash tool. Remove the containers, network and
  volume afterwards.

## 4. Release

- Bump `VERSION` (e.g. 1.31 → 1.32) and add the version to the top of `frontend/src/lib/changelog.ts`
  (`version`, `date` YYYY-MM-DD, `changes`: sentences a shop owner understands).
- Remove a `frontend/node_modules` symlink before `git add` (`.gitignore` does not match a symlink).
- Commit: subject `v1.32: <user-facing summary>`, body as bullets of what changed and how it was checked.

## 5. Push to main

```bash
git fetch -q origin && git rebase origin/main
git push origin HEAD:main
```

If `main` moved, rebase again; resolve conflicts in `VERSION` / `changelog.ts` by taking the next free version.
Fast-forward the shared checkout only when its dirty files do not overlap: `git -C /root/Annex-Prime merge --ff-only origin/main`.

## 6. Deploy (this server is production)

```bash
docker compose --env-file /root/Annex-Prime/.env -f compose.production.yaml --project-directory /root/annex-<name> build app
cd /root/Annex-Prime && docker compose -f compose.production.yaml up -d --no-build app
```

A change to the services themselves (one added or taken away) also needs `up -d --no-build --remove-orphans`.
Then confirm: `docker compose -f compose.production.yaml ps`, `curl -s https://one.anxme.in/api/status` →
`{"status":"ok"}`, and `docker compose -f compose.production.yaml logs --since 2m app` shows no errors. The Caddyfile is bind-mounted: after editing it,
`docker compose -f compose.production.yaml restart caddy`.
