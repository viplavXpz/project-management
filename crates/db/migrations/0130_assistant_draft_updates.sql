-- One project being set up is one draft (18 Dec 2026, owner's feedback).
--
-- Asking the helper for more changes, and the person's own edits on the Create screen, now
-- update the stored draft (`app.assistant_drafts`, 0121) under the same id and link, instead of
-- each answer storing another one.
--
-- - `version`: goes up by one each time the draft is written. A writer names the version it read,
--   so two writers (the screen while the helper works, or two tabs) never silently overwrite one
--   another: the later one is told and puts both sides' changes together.
-- - The app may now rewrite what a draft holds and push back its expiry. Still its maker's own
--   rows only (the 0121 policies), still never the id, the maker or the studio, and still no
--   delete.
--
-- Expand-only: one column with a constant default and wider column grants. The release running
-- before this one names its columns, so it neither sees nor needs `version`.

alter table app.assistant_drafts
    add column version integer not null default 1 check (version > 0);

grant update (named, draft, notes, helper_fields, expires_at, version)
    on app.assistant_drafts to xp_app;
