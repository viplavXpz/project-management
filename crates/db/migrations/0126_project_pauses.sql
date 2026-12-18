-- Pausing a project (owner decision, 18 Dec 2026; docs/superpowers/specs/
-- 2026-12-18-rounds-and-delays-design.md). A person who may edit the project puts it on hold:
-- reminders to the client stop, nothing counts as late, and when it is picked up again the open
-- dates move by the working days it was paused (the resume dialog shows the move; nothing moves
-- by itself). The client is always told, by email and an "On hold" line, with the optional reason.
--
-- One row per pause; at most one open pause per project. The client reads their project's rows
-- (the reason is written for them); only the studio writes, under the project lock
-- (`db::pauses`). Expand-only: one new table, its policies and grants.

create table app.project_pauses (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    -- The IST day the pause starts: the first day that does not count.
    paused_on    date not null,
    paused_at    timestamptz not null,
    paused_by    uuid not null,
    -- For the client: "Waiting for the new packaging artwork."
    reason       text null
                 check (reason is null or (btrim(reason) <> '' and char_length(reason) <= 200)),
    -- The IST day it was picked up again: the first day that counts again.
    resumed_on   date null,
    resumed_at   timestamptz null,
    resumed_by   uuid null,
    -- The working days it lasted, and whether the open dates were moved by them on resume.
    working_days int null check (working_days is null or working_days >= 0),
    dates_moved  boolean null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (paused_by, studio_id) references app.users (id, studio_id),
    foreign key (resumed_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    check ((resumed_at is null) = (resumed_on is null)),
    check ((resumed_at is null) = (resumed_by is null)),
    check ((resumed_at is null) = (working_days is null)),
    check ((resumed_at is null) = (dates_moved is null)),
    check (resumed_on is null or resumed_on >= paused_on)
);
create unique index project_pauses_one_open on app.project_pauses (project_id)
    where resumed_at is null;
create index project_pauses_project_idx on app.project_pauses (project_id, paused_on);

alter table app.project_pauses enable row level security;
alter table app.project_pauses force row level security;
create policy owner_all on app.project_pauses as permissive for all to xp_migrator
    using (true) with check (true);
-- Both sides read the pauses of the projects they see.
create policy app_select on app.project_pauses as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
-- Only the studio pauses and resumes.
create policy app_insert on app.project_pauses as permissive for insert to xp_app
    with check ((select app.current_side()) = 'studio'
                and project_id in (select app.visible_project_ids()));
create policy app_update on app.project_pauses as permissive for update to xp_app
    using ((select app.current_side()) = 'studio'
           and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio'
                and project_id in (select app.visible_project_ids()));

-- Who paused or resumed is the studio's business: the application never selects those columns.
grant select (id, studio_id, project_id, paused_on, paused_at, reason, resumed_on, resumed_at,
              working_days, dates_moved)
    on app.project_pauses to xp_app;
grant insert on app.project_pauses to xp_app;
grant update (resumed_on, resumed_at, resumed_by, working_days, dates_moved)
    on app.project_pauses to xp_app;
-- The notifier reads whether a project is on hold (reminders stop, so do the daily warnings)
-- and words the client's email from the pause (0028's pattern: reads for wording).
create policy notifier_select on app.project_pauses as permissive for select to xp_notifier
    using (true);
grant select on app.project_pauses to xp_notifier;
