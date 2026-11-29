# Plan 1 (Foundation): build record

What happened while building [Plan 1](2026-11-28-plan-01-foundation.md), so the decisions and the
open items live in the repository and not only in a scratch folder. The numbered decisions made
along the way (R1 to R21 and later) are in [`2026-11-28-plan-01-foundation-rulings.md`](2026-11-28-plan-01-foundation-rulings.md).

Branch `plan-01-foundation`. Tasks 1 to 9 were built by one fresh agent each and reviewed by a
separate reviewer after every task (security-critical ones were sent back for fixes: see below).
Tasks 10 to 13 were built directly, test first. A final whole-branch review then ran, and its
findings were handled in one pass.

## Findings that mattered most (all fixed, each with a test that failed first)

| Where | What was wrong | Found by |
|---|---|---|
| Task 4 | The database allowed deleting or rescoping built-in roles | Task review |
| Task 5 | A made-up sign-in challenge id could be told apart from a real one, revealing which emails belong to clients | Task review (measured: 0 of 5000 vs 194 of 400) |
| Task 5 | A NUL character in an email made the "same answer for everyone" request return a 500 | Re-review |
| Task 6 | The in-code permission check had no test that failed without it | Task review |
| Task 8 | Revoking an invitation revealed whether an email already had an account; a client lead could invite someone into a role stronger than their own | Task review |
| Task 11 | A form submitted before the page loaded would put the person's email in the address bar | Browser test |
| Final | Accept both Google issuer spellings; a refused "resend" rotated the browser cookie and stranded a code the person held; preview "exit" could swap a different person's session for the Admin's; the running API held the database owner's password; the per-address sign-in limit was too tight for office networks; the test-only endpoints had no runtime or build-time guard | Final review |

## Not fixed, on purpose: launch blockers

Safe to merge, **not safe to expose to the internet** until done (also in the README):

1. **Unbounded sign-in records.** Every code request writes a row (decoys included, so answers do
   not reveal who has an account) and the malformed-input path is not rate-limited. Needs a
   per-address limiter on `/api/auth/code/request` for all outcomes, and a background purge of
   expired `otp_challenges`, `otp_send_log`, `sessions` and `invite_throttle_log` rows.
2. **No daily cap on failed guesses per person across codes** (about 60 guesses an hour per
   email today). The trade-off to document: it also lets an attacker lock someone out for a while.
3. **Row-level security covers projects and project members only.** People, roles, invitations
   and the audit log are scoped to the studio; the application check is the only thing limiting
   a client to their own. The next plan's migration should add client-aware policies, at least
   for the audit log, invitations and people.

## Never verified here

- Docker images (no Docker engine on the build machine): the Compose file validates, the Rust and
  web builds are proven.
- Google Workspace, Amazon SES and the Meta WhatsApp Cloud API: only fakes and local mock servers.
- Real phones (WhatsApp's in-app browser, iPhone), see the design document, section 14.

## Smaller items deferred (none blocks merge)

- Browser: body-less POSTs (`preview/{id}`, resend, sign-out, preview exit) rely on `SameSite=Lax`
  alone, so add an `Origin`/`Sec-Fetch-Site` check; add `Cache-Control: no-store` to the API and
  signed-in pages; consider `__Host-` cookie names (the web app hardcodes `xp_session`).
- Deployment: `.dockerignore` should use `**/.env*`; add health checks and graceful shutdown;
  `grant xp_app to xp_migrator` in the production roles script is only needed by tests.
- Sign-in: the identifier stays in `sessionStorage` after a successful sign-in; one test lacks
  the `+91-98765-43210` variant at the API level.
- Permissions: a freelancer can be given an admin-class capability through a custom role; the
  studio branch of `can()` does not itself reject client-only capabilities (role editing does).
- Google: also require the verified email's domain to equal `hd`; validate `iat`/`nbf`; parse the
  key set leniently; split the 765-line `auth/google.rs`.
- Many tiny test-quality and cosmetic notes from the per-task reviews are in the ledger
  (`.superpowers/sdd/.../progress.md`, lines containing `minor (deferred)`), not copied here.
