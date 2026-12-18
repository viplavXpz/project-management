-- Import review decisions are remembered (Apollo de-duplication, 18 Dec 2026; Twenty's
-- "tombstones").
--
-- When the sales lead decides a review row (merge, add as new, leave out, mark as a repeat), the
-- decision is kept against the row's fingerprint: the keys that say who the row is (email,
-- LinkedIn, Apollo ids, numbers, name and company, normalised). Importing the same row again
-- does not put it back in the queue:
-- - a row left out is left out again, while its doubt is the same one;
-- - a row merged, added as new or marked as a repeat goes into the lead it went to then, while
--   that lead is still one of the row's matches (fill blanks only: no status taken).
-- Anything else (the lead gone, a new doubt) asks again.
--
-- One decision per fingerprint and studio: the newest wins. `person_id` has no foreign key: a
-- lead removed later only makes the memory stop applying.
--
-- Access: as the other import tables (0061): sales.import or the sales system context.
-- Expand-only: a new table.

create table app.sales_import_memory (
    studio_id   uuid not null references app.studios (id),
    fingerprint text not null check (length(fingerprint) between 1 and 2000),
    reason      text not null check (length(reason) <= 100),
    decision    text not null check (decision in ('merge', 'create', 'skip', 'mark_repeat')),
    person_id   uuid null,
    job_id      uuid not null,
    n           int not null,
    decided_by  uuid null,
    decided_at  timestamptz not null,
    primary key (studio_id, fingerprint),
    foreign key (job_id, studio_id) references app.sales_import_jobs (id, studio_id) on delete cascade
);
create index sales_import_memory_job_idx on app.sales_import_memory (job_id);

alter table app.sales_import_memory enable row level security;
alter table app.sales_import_memory force row level security;
create policy owner_all on app.sales_import_memory as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_all on app.sales_import_memory as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));
grant select, insert, update, delete on app.sales_import_memory to xp_app;
