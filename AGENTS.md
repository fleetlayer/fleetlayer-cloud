# Fleetlayer cloud

The hosted side of Fleetlayer: today the waitlist for hosted Fleetlayer at app.fleetlayer.ai, on the Laravel Rust
starter kit carried over from VisualCI (see NOTICE). The design is in `docs/design.md`; update it in the same change
when the architecture changes. The public Fleetlayer repository (fleetlayer/fleetlayer) holds the open-source product
and the fleetlayer.ai site. This one is public too, under AGPL-3.0-only (since 8 Dec 2026, for free CI minutes);
it may go private again later, so nothing in it may depend on its being public.

## Rules

- **Never push to `main`; every change goes through a pull request**, merged once CI is green.
- Claim only what's decided about hosted Fleetlayer. The waitlist's copy says a hosted control plane and managed
  machines, and that Fleetlayer stays open source. Don't add prices, dates or features until Nathan decides them.
- The waitlist keeps as little as it can: an address nobody confirms goes after 7 days, rate-limit records after a
  day, a sent confirmation's links after an hour. Leaving deletes the row and its emails. Keep it that way, and keep
  the privacy line on the form true.
- No third-party captcha, analytics or trackers on the waitlist pages: bot protection is the honeypot field and the
  per-address rate limit (`app/src/waitlist.rs`).
- Build Rust in CI or on a build machine, never on a small agent VM: `scripts/on-dev check|clippy|fix|test`. app/'s
  tests need Postgres: run them with `scripts/on-dev run env
  FLEETLAYER_APP_TEST_DATABASE_URL=postgres://...@127.0.0.1:55433/fleetlayer_cloud_test_<story> cargo test -p
  fleetlayer-cloud`. On docspring-dev that's its Postgres (a database of your own per story); on a pool box the run
  starts its own Postgres in Docker.
- `docs/environment-variables.md` and `app/.env.example` are generated from `app/src/config.rs`: after changing a
  setting, run app/'s tests with `FLEETLAYER_GOLDEN_UPDATE=1` and commit both. CI fails when they differ.
- **One command for CI:** `mise run ci` runs every CI job's commands before the image (`mise tasks` lists them).
  `mise run checks` is the fast part, with no build. The checks job's list is `scripts/ci/checks` alone; a new check
  goes there, and in lefthook.yml when it's quick enough for every commit.
- **Hooks and checks.** After cloning or making a worktree, run `mise install && lefthook install`. The pre-commit
  hook formats Rust (rustfmt) and the frontend (oxfmt, `frontend/.oxfmtrc.json`) and fixes spelling (typos), restaging
  what it changes; CI never checks formatting. It also runs what CI's `checks` job runs: Betterleaks on the staged
  change, actionlint and zizmor on workflows, hadolint on the Dockerfile, ShellCheck on scripts, oxlint on the frontend
  (`frontend/.oxlintrc.json`: each rule turned off there says why in the PR that turned it off). CI adds `cargo deny check` (advisories,
  licences, sources: `deny.toml`), `cargo shear` (unused crates and files; exceptions in `app/Cargo.toml`) and `pnpm
  knip` (unused frontend files, exports and dependencies; `frontend/knip.json`). Delete dead code rather than ignore it. Tool versions are in `mise.toml`.
- Actions are pinned to commit SHAs (`pinact run` pins a new one; zizmor fails an unpinned one) and images by digest.
  Dependabot moves both, after a 7-day cooldown; upgrade by hand only to a release at least 7 days old.
  Rust moves by hand: `rust-toolchain.toml` and the Dockerfile's `rust:` image together; Node by hand from LTS to LTS.
- On main, the image job scans the pushed image with Trivy (fixable HIGH or CRITICAL fails it, so nothing deploys)
  and boots it against a throwaway Postgres (`scripts/ci/image-smoke <image>`: migrations, the pages, the worker and
  the scheduler). A new setting that production requires needs a placeholder in that script.
  The runtime stage runs `apt-get upgrade`, so a Debian fix lands without waiting for a new base image. No build
  provenance yet.
- End-to-end tests (`e2e/`, Playwright): `scripts/ci/e2e` serves the built frontend from a debug build with a fresh
  database, `APP_ENV=local` and the development sign-in, and clicks through the waitlist, sign-in and staff pages. Run it on a
  build box: `scripts/on-dev run sh -c 'cargo build -q -p fleetlayer-cloud && (cd frontend && pnpm install && pnpm
  build) && (cd e2e && pnpm install) && E2E_PORT=<free> E2E_FAKES_PORT=<free>
  DATABASE_URL=postgres://...@127.0.0.1:55433/<db> scripts/ci/e2e'`. On docspring-dev it uses that Postgres; on a
  pool box it gets its own in Docker, and Playwright's Chromium. CI's
  `e2e` job runs it before the image is built, and sends each `shot()` to VisualCI (project `docspring/fleetlayer-cloud`,
  build `e2e`). No retries: a flaky test fails. A new page worth guarding gets a test and a `shot()`; keep screenshots
  free of the clock and random data (fresh database, fixed addresses), so two runs give the same pixels.
  `VisualCI: e2e` is a required check on main, so a pull request with new or changed shots doesn't merge until
  they're approved. Nobody else reviews them: the author looks at each one (`get_pr_changeset`, then `get_snapshot`
  with `crop: changed`) and approves only the changes they meant, before or right after `gh pr merge --auto`.
- Files stay short enough to read whole: code up to 500 lines, tests up to 1,000 (`scripts/ci/check-file-length`).
  Split a file that reaches its cap. The files that were already longer are listed in
  `scripts/ci/file-length-exceptions` and may only shrink; never add a line there or raise a number.
- No copy-paste: jscpd (`.jscpd.json`) fails on a block of 10 lines and 70 tokens repeated anywhere in the code or
  tests. Move the shared part into a function (test setup into `app::testing::fixtures`) rather than raising the limit.
- Coverage has floors just under main's: the app's tests run under `cargo llvm-cov` in CI (`FLOOR`, line coverage, in
  ci.yml's app job), and the frontend's under `pnpm test --coverage` (`thresholds` in `frontend/vitest.config.ts`).
  Both count every source file, tested or not. Raise a floor when coverage goes up; never lower one to get a change
  through.
- A silenced lint says why beside it: `#[expect(<lint>, reason = "…")]` in Rust (Clippy denies `#[allow]`),
  `// oxlint-disable-next-line <rule> -- <reason>` in the frontend (oxlint fails an unused one and `@ts-ignore`),
  `# shellcheck disable=SCnnnn # <reason>` in scripts (`scripts/ci/check-suppressions`). Fix the code first; silence
  a lint only when the rule is wrong for that line.
- Migrations (`app/database/migrations/`) are named `YYYY_MM_DD_NNNNNN_name.rs`. `scripts/ci/check-migrations`
  fails a duplicate timestamp, a renamed or removed migration that main already has, and a new one that sorts before
  main's newest: after a rebase, give yours a later timestamp.
- Expand, then contract. Migrations run before the rollout, so the release still serving reads the new schema for a
  while. `scripts/ci/migration_safety.py` fails a new migration that drops, renames or retypes a column or table that
  main's `app/src` still names, or adds a NOT NULL column with no default. Add the new column and copy the data in
  one change, stop reading the old one, and drop it in a later change. A name the old code uses for something else:
  `-- contract: <name>: <why>` in the migration.
- New migrations don't lock busy tables (Squawk, `scripts/ci/squawk_migrations.py`): start each with
  `SET LOCAL lock_timeout = '5s';`, add a NOT NULL column with a default, and add constraints and foreign keys
  `NOT VALID`, then `VALIDATE` them in a later statement. A deliberate exception is `-- squawk-ignore <rule>` in the
  SQL, with its reason on the comment line above. The rules left out, and why, are listed in the script.
- An ignore needs its reason beside it: `deny.toml`'s advisory ignores (and a date to revisit), `.betterleaks.toml`
  for placeholder values, `.betterleaksignore` only for findings already in history, `_typos.toml` for words misspelt
  on purpose, `.hadolint.yaml` for rules that don't fit, `.trivyignore.yaml` with an expiry of six months at most.
- A test never skips quietly: when a service it needs is missing, it fails with a message naming the service.
- Every background process (the worker, the scheduler's tasks) ships with a heartbeat that checks the work is done,
  not just that the process is up, in the same change (`app/src/heartbeat.rs`, `/status`).
- Production reads its secrets from 1Password through the cluster's ExternalSecrets (talira-ai/infra,
  `k3s/resources/fleetlayer-cloud/`). Before moving, renaming or deleting one of those items, tell the
  `talira infra@agents-talira` session so the ExternalSecret changes first.
- Deploys: CI pushes the image digest to talira-ai/infra and ArgoCD applies it, normally within about 3 minutes
  (`https://api.fleetlayer.ai/status` gives the running `commit`). CI's `smoke` job then waits for the rollout and
  checks production answers (`scripts/ci/smoke <commit>`, also by hand). Ask `talira infra@agents-talira` about a
  stuck rollout. The API is on api.fleetlayer.ai: the app host returns 404 for `/api/v1/*` on purpose.
- Files carried over from VisualCI keep a "From VisualCI (Apache-2.0), changed: ..." note when you change them
  substantially; new files don't need one.
- Any UI design: load the `hallmark` skill and the frontend design skills before writing markup or CSS. The waitlist
  pages follow fleetlayer.ai's look (system theme, light and dark, the cobalt accent).
- No browser `<select>` (Nathan, 8 Dec 2026, for every product): use `Select` from `frontend/src/components/Select.tsx`,
  which is as tall as the inputs beside it and draws its own chevron and list. oxlint fails a bare `<select>`. In e2e
  tests, pick an option with `pick()` from `e2e/tests/select.ts`: Playwright's `selectOption` can't reach the list.
