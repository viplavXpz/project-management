# Review fixes (before Plan 3)

Source: `.superpowers/sdd/review-2026-11-30/REPORT.md` (first pass, decisions) and `REPORT-v2.md` (second pass).
Scope (user, 30 Nov): every Critical and Important item. Minors only where a fix touches the same code anyway.
Branch: `review-fixes`. Execution: inline, TDD per task (failing test first), ledger in
`.superpowers/sdd/review-fixes/progress.md`.

## User decisions that bind this plan
- Deleting a milestone with an agreed date **and changing its kind to internal** become a client-approved
  *removal request* (same primitive as a date change).
- Studio access: removed automatically when someone's last assignment on the project goes, and by hand from a
  "Studio people" list.
- A reopened plan stays In production; the client keeps seeing the last sent/confirmed snapshot until the next send.
- Client health uses client-facing dates only; internal overruns are studio-only; never-sent drafts never Late.

## Tasks

### Criticals
1. **Role escalation (C-1).** `PATCH /api/admin/users/{id}` and staff invitations refuse a role whose capabilities
   exceed the actor's (`role_exceeds_actor`), and refuse changing one's own role (`own_role`).
2. **Preview target (C-3).** Refuse previewing a user holding any capability the previewer lacks
   (`preview_target_stronger`).
3. **Kind change on an agreed milestone (C-2).** Refuse (`date_locked`) a kind change client-facing → internal while
   `agreed_date` is set; UI disables the select; audit records before/after values.
4. **Removal request (P-1 + C-2).** `date_change_requests` gains `kind` (`move` | `remove`), `to_date` nullable for
   removals. Lead asks to remove an agreed milestone (or make it internal); client lead approves → milestone removed
   (or made internal) in the change window; decline keeps it. UI on both sides.

### Data integrity and locking
5. **Locks (B-1, B-2, B-4, B2-8).** `lock_project` first on task create/update/status/delete, milestone set_status,
   set_assignees, template apply; `lock_project` uses `FOR NO KEY UPDATE`.
6. **Stranded tasks (B-3).** Milestone date edits refused with `tasks_outside_milestone`; task updates re-check the
   window only when task dates change.
7. **Snapshot vs live (B2-2).** Date-change requests refused while a plan is Sent (`plan_sent`); confirm compares the
   snapshot's client-facing content with live rows (`plan_changed`).
8. **History survives deletion (B2-3).** Date-change requests keep `milestone_name` and survive milestone deletion
   (`on delete set null`); milestone audit entries carry before/after values.
9. **Order by due date (P-5, B2-4).** `check_plan_ready` orders on due date (agreed date when set); a request or
   approval whose new date breaks client-facing order is refused (`dates_out_of_order`).
10. **Template dates (P-6).** Applied template milestones are marked `dates_placeholder`; sending refuses
    (`dates_not_set`) while any remain; the send button asks for confirmation listing the client-facing dates.
11. **Resend and silent withdrawal (P-9).** Re-sending unchanged content keeps the version; the UI warns before a
    save that withdraws a sent plan.
12. **Client view of a reopened plan (P-2, P-14, P-3).** Stage stays In production after first confirmation with a
    "plan update" marker; client milestone list comes from the last sent/confirmed snapshot while Draft; client
    health/late/due counters use client-facing milestones only; never-sent drafts never Late; Delivered requires a
    confirmed plan (B2-7).
13. **Split into tasks (P-8).** First split does not lower the milestone's status; refused on a Done milestone;
    milestone assignees cleared (access check runs).

### People, access, invitations
14. **Invitations (S-8, S-9, S-2).** Studio inviters get the real outcome; Workspace-domain addresses refused on
    project invitations; client inviters cannot revive `removed` memberships; concealed outcomes are indistinguishable because a
    client inviter's own pending invitees stay off their People list until they sign in (ruling: simpler than a
    placeholder row); admin can delete a never-accepted invitee.
15. **Deactivated assignees (F-11).** Deactivation removes the person's milestone and task assignments; lists mark
    deactivated people.
16. **Freelancer access end (P-3 v2).** Editable on Admin → People; "Access ended" status; ended freelancers are not
    assignable and cannot be previewed.
17. **Who can confirm (P-4 v2, F-16).** Count only active (or unexpired invited) members holding `plan.confirm`;
    `/people` returns `can_confirm`; removing the last confirmer while a plan or request waits is refused
    (`last_confirmer`).
18. **Change a client person's role (P-7).** Studio users can change a client person's project role.
19. **Studio people on a project (P-4).** List with Remove; removing the last assignment removes membership;
    removal clears that person's assignments.

### Web behaviour
20. **Shared mutate helper (F-1/2/3/4/6/20).** One helper: busy guard with a distinct "skipped" result, try/catch,
    error text, toast, invalidate (also after stale-state refusals), focus return; field copies rebase on new data;
    PATCH sends only changed fields.
21. **Wrong company (F-12)** and **dropdowns save per arrow (F-13)**: explicit apply for status/role; reset on
    failure.

### Ops
22. **Startup and runtime safety (O-2, O-3, O-4, O-7, O-8, O-12, O-14, O-16, O-19).** Graceful shutdown, request
    logs at INFO + Caddy access log + log rotation, healthchecks via a `healthcheck` subcommand, `:?` env guards,
    `pg_isready -h`, refuse fake providers on a public origin, `/api/me` 5xx is an error page not sign-in,
    statement/idle timeouts + request timeout + `DB_POOL_SIZE`, `01-roles.sh` executable.
23. **Delivery reliability (O-13).** Sends record a delivery row with status; SES timeout; invite template language.
24. **CI and backups (O-1, O-5, O-11, O-15).** Needs the user: a Git remote, a registry, a backup target. Prepared
    as files (CI jobs for web build + images + migration check; nightly `pg_dump` script to B2; worker resource
    limits) and wired once the user provides them.

## Done means
`cargo test --workspace`, `cargo clippy --workspace --all-targets -D warnings`, `npm run check`, Playwright suite
all green; one fresh whole-branch review at the end.
