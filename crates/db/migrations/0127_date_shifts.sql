-- Moving dates after a delay (owner decision, 18 Dec 2026; docs/superpowers/specs/
-- 2026-12-18-rounds-and-delays-design.md). The portal suggests a shift when the client answered
-- late, when the studio is late, or when a paused project is picked up again; a person who may ask
-- for date changes decides. Each decision is one row here: the dates moved (the client is late, or
-- the project was paused: agreed dates move too and the client is emailed), they stay (the studio
-- absorbs the delay), or the client was asked to approve new dates (the studio is late on dates
-- the client agreed: one grouped request, approved with one press).
--
-- Studio-only, like the delay flags. A suggestion itself is never stored: it is worked out when it
-- is read, and a decision here is what stops it from being suggested again.
--
-- Expand-only: one new table; `date_change_requests.group_id` ties the requests of one ask.

create table app.date_shifts (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    project_id    uuid not null,
    cause         text not null check (cause in ('client_late', 'studio_late', 'pause')),
    -- What was late: the review version (client late), the milestone (studio late), the pause.
    subject_kind  text not null check (subject_kind in ('version', 'milestone', 'pause')),
    subject_id    uuid not null,
    -- The due day that was missed (the pause's first day for a pause).
    due_on        date not null,
    -- Working days moved (or that would have been, for `kept`).
    days          int not null check (days >= 0),
    scope         text null check (scope is null or scope in ('from_here', 'before_delivery')),
    outcome       text not null check (outcome in ('moved', 'kept', 'asked')),
    -- The steps and their dates before and after: `[{milestone_id, kind, start_from, start_to,
    -- end_from, end_to, agreed_from?, agreed_to?}]`.
    moves         jsonb not null default '[]' check (jsonb_typeof(moves) = 'array'),
    -- The ask's requests (outcome `asked`).
    group_id      uuid null,
    note          text null check (note is null or char_length(note) <= 500),
    decided_by    uuid not null,
    decided_at    timestamptz not null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (decided_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    check ((outcome = 'asked') = (group_id is not null)),
    check (outcome = 'kept' or scope is not null)
);
create index date_shifts_project_idx on app.date_shifts (project_id, subject_id);

alter table app.date_shifts enable row level security;
alter table app.date_shifts force row level security;
create policy owner_all on app.date_shifts as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_studio_visible on app.date_shifts as permissive for all to xp_app
    using ((select app.current_side()) = 'studio'
           and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio'
                and project_id in (select app.visible_project_ids()));
-- The client's approval of an ask moves the steps and tasks the ask planned: their own transaction
-- reads the ask, only while the server has the change window open (as for tasks, 0025).
create policy app_client_window_select on app.date_shifts as permissive for select to xp_app
    using ((select app.change_window_open()) and project_id in (select app.visible_project_ids()));
grant select, insert on app.date_shifts to xp_app;
-- The notifier's daily warnings leave alone what somebody already decided.
create policy notifier_select on app.date_shifts as permissive for select to xp_notifier
    using (true);
grant select on app.date_shifts to xp_notifier;

-- One ask of the studio's: the requests that move several agreed dates together. The client
-- approves (or declines) them as one.
alter table app.date_change_requests add column group_id uuid null;
create index date_change_requests_group_idx on app.date_change_requests (group_id)
    where group_id is not null;
