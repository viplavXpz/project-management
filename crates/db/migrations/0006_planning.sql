-- Planning: project settings, milestones, tasks, plans, date-change requests, delay flags,
-- studio notes, templates and the working calendar (Plan 2).
--
-- Row-level security for the new tables is client-aware (the Plan 1 launch blocker):
-- * client-visible, project-scoped tables (milestones, plan_snapshots, date_change_requests,
--   studio_notes): rows of the projects the context user may see. Which *columns* a client gets
--   is decided by per-audience queries in the db crate (data is removed, not hidden).
-- * studio-only tables (tasks, milestone_assignees, client_delay_flags, templates, the working
--   calendar): additionally require the context user to be on the studio side, so a client
--   reading the table directly as xp_app sees nothing.
-- Same conventions as 0001/0002: every tenant row has studio_id and composite foreign keys;
-- FORCE RLS with an explicit xp_migrator policy; instants are supplied by the application.

------------------------------------------------------------------------------------------
-- Helpers
------------------------------------------------------------------------------------------

-- The context user's side ('studio' | 'client'); null without a context or when deactivated.
create function app.current_side() returns text
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.side
    from app.users u
    where u.id = app.current_user_id()
      and u.status <> 'deactivated'
$$;

-- Whether the context user is an active studio user whose role reaches every project
-- (project scope 'all'). The capability itself (project.create) is checked by domain::can().
create function app.can_create_projects() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.users u
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
        where u.id = app.current_user_id()
          and u.status = 'active'
          and u.side = 'studio'
          and r.project_scope = 'all'
    )
$$;

revoke all on function app.current_side() from public;
revoke all on function app.can_create_projects() from public;
grant execute on function app.current_side() to xp_app;
grant execute on function app.can_create_projects() to xp_app;

------------------------------------------------------------------------------------------
-- Projects: settings and lifecycle
------------------------------------------------------------------------------------------

alter table app.projects
    add column job_type text null check (job_type is null or btrim(job_type) <> ''),
    add column round_limit int not null default 3 check (round_limit >= 0),
    add column feedback_send_mode text not null default 'any_member'
        check (feedback_send_mode in ('any_member', 'client_lead_only')),
    add column plan_status text not null default 'draft'
        check (plan_status in ('draft', 'sent', 'confirmed')),
    add column delivered_at timestamptz null,
    add column archived_at timestamptz null,
    add column updated_at timestamptz null;

------------------------------------------------------------------------------------------
-- Milestones and tasks
------------------------------------------------------------------------------------------

create table app.milestones (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    project_id    uuid not null,
    position      int  not null check (position >= 0),
    name          text not null check (btrim(name) <> ''),
    kind          text not null check (kind in ('review', 'internal', 'delivery')),
    status        text not null default 'not_started'
                  check (status in ('not_started', 'in_progress', 'done')),
    planned_start date not null,
    planned_end   date not null,
    -- Set only when the client confirms a plan; moved only by an approved date-change request.
    agreed_date   date null,
    completed_at  timestamptz null,
    created_at    timestamptz not null default now(),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    unique (id, studio_id),
    unique (id, project_id, studio_id),
    constraint milestones_position_key unique (project_id, position) deferrable initially deferred,
    check (planned_start <= planned_end),
    -- A locked milestone can finish earlier but never later than it was agreed.
    check (agreed_date is null or planned_end <= agreed_date),
    -- Only what the client sees carries an agreed date.
    check (agreed_date is null or kind <> 'internal'),
    check ((status = 'done') = (completed_at is not null))
);
create index milestones_project_idx on app.milestones (project_id);
create unique index milestones_one_delivery on app.milestones (project_id) where kind = 'delivery';

-- Backstop for "client-agreed dates never change without the client's approval": an agreed
-- date can be written only inside a transaction that declared the reason with
-- set_config('app.allow_agreed_change', 'on', true) (plan confirmation, an approved
-- date-change request). Any other update of the column fails, whoever runs it.
create function app.guard_agreed_date() returns trigger
language plpgsql
as $$
begin
    if new.agreed_date is distinct from old.agreed_date
       and coalesce(current_setting('app.allow_agreed_change', true), '') <> 'on' then
        raise exception 'agreed_date_locked' using errcode = 'P0001';
    end if;
    return new;
end
$$;
create trigger milestones_agreed_guard before update on app.milestones
    for each row execute function app.guard_agreed_date();

create table app.tasks (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    milestone_id     uuid not null,
    project_id       uuid not null,
    position         int  not null check (position >= 0),
    name             text not null check (btrim(name) <> ''),
    status           text not null default 'not_started'
                     check (status in ('not_started', 'in_progress', 'done')),
    planned_start    date not null,
    planned_end      date not null,
    assignee_user_id uuid null,
    created_at       timestamptz not null default now(),
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete cascade,
    foreign key (assignee_user_id, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    constraint tasks_position_key unique (milestone_id, position) deferrable initially deferred,
    check (planned_start <= planned_end)
);
create index tasks_milestone_idx on app.tasks (milestone_id);
create index tasks_assignee_idx on app.tasks (assignee_user_id);

create table app.milestone_assignees (
    milestone_id uuid not null,
    user_id      uuid not null,
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    primary key (milestone_id, user_id),
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete cascade,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index milestone_assignees_user_idx on app.milestone_assignees (user_id);

------------------------------------------------------------------------------------------
-- Plans, date changes, delay flags, studio notes
------------------------------------------------------------------------------------------

create table app.plan_snapshots (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    version      int  not null check (version >= 1),
    status       text not null check (status in ('sent', 'confirmed', 'withdrawn', 'superseded')),
    -- What the client was shown: client-facing view only (no assignees, no internal dates).
    content      jsonb not null,
    sent_by      uuid not null,
    sent_at      timestamptz not null,
    confirmed_by uuid null,
    confirmed_at timestamptz null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (sent_by, studio_id) references app.users (id, studio_id),
    foreign key (confirmed_by, studio_id) references app.users (id, studio_id),
    unique (project_id, version),
    check ((confirmed_by is null) = (confirmed_at is null))
);
create unique index plan_snapshots_one_sent on app.plan_snapshots (project_id) where status = 'sent';

create table app.date_change_requests (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    milestone_id uuid not null,
    from_date    date not null,
    to_date      date not null,
    reason       text not null check (btrim(reason) <> ''),
    status       text not null default 'pending'
                 check (status in ('pending', 'approved', 'declined', 'withdrawn')),
    requested_by uuid not null,
    requested_at timestamptz not null,
    decided_by   uuid null,
    decided_at   timestamptz null,
    decision_note text null,
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete cascade,
    foreign key (requested_by, studio_id) references app.users (id, studio_id),
    foreign key (decided_by, studio_id) references app.users (id, studio_id),
    check (from_date <> to_date)
);
create unique index date_change_one_pending on app.date_change_requests (milestone_id)
    where status = 'pending';
create index date_change_project_idx on app.date_change_requests (project_id);

create table app.client_delay_flags (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    milestone_id uuid null,
    expected_on  date not null,
    arrived_on   date not null,
    note         text not null default '',
    source       text not null check (source in ('manual', 'auto')),
    flagged_by   uuid null,
    created_at   timestamptz not null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete set null (milestone_id),
    foreign key (flagged_by, studio_id) references app.users (id, studio_id)
);
create index client_delay_flags_project_idx on app.client_delay_flags (project_id);

create table app.studio_notes (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    project_id uuid not null,
    -- An empty body clears the note.
    body       text not null check (char_length(body) <= 200),
    posted_by  uuid not null,
    posted_at  timestamptz not null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (posted_by, studio_id) references app.users (id, studio_id)
);
create index studio_notes_project_idx on app.studio_notes (project_id, posted_at desc);

------------------------------------------------------------------------------------------
-- Templates and the working calendar (studio-wide)
------------------------------------------------------------------------------------------

create table app.milestone_templates (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    name       text not null check (btrim(name) <> ''),
    created_at timestamptz not null default now(),
    unique (id, studio_id)
);
create unique index milestone_templates_name_key on app.milestone_templates (studio_id, lower(name));

create table app.template_milestones (
    template_id uuid not null,
    studio_id   uuid not null references app.studios (id),
    position    int  not null check (position >= 0),
    name        text not null check (btrim(name) <> ''),
    kind        text not null check (kind in ('review', 'internal', 'delivery')),
    primary key (template_id, position),
    foreign key (template_id, studio_id) references app.milestone_templates (id, studio_id) on delete cascade
);

-- ISO weekdays: 1 = Monday ... 7 = Sunday. Default Monday to Saturday, 09:00 to 18:00 IST.
create table app.working_calendar (
    studio_id        uuid primary key references app.studios (id),
    working_weekdays smallint[] not null default '{1,2,3,4,5,6}'
                     check (cardinality(working_weekdays) between 1 and 7
                            and working_weekdays <@ array[1,2,3,4,5,6,7]::smallint[]),
    day_start        time not null default '09:00',
    day_end          time not null default '18:00',
    check (day_start < day_end)
);

create table app.holidays (
    studio_id uuid not null references app.studios (id),
    on_date   date not null,
    name      text not null check (btrim(name) <> ''),
    primary key (studio_id, on_date)
);

-- Every studio has a calendar row (existing studios now; new ones through the trigger).
insert into app.working_calendar (studio_id) select id from app.studios;

create function app.create_default_calendar() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.working_calendar (studio_id) values (new.id) on conflict do nothing;
    return new;
end
$$;
create trigger studios_default_calendar after insert on app.studios
    for each row execute function app.create_default_calendar();

-- Trigger functions cannot be called directly; the privileges follow the schema's convention
-- (nothing for PUBLIC, EXECUTE for xp_app) so the catalogue check stays uniform.
revoke all on function app.guard_agreed_date() from public;
revoke all on function app.create_default_calendar() from public;
grant execute on function app.guard_agreed_date() to xp_app;
grant execute on function app.create_default_calendar() to xp_app;

------------------------------------------------------------------------------------------
-- Row-level security
------------------------------------------------------------------------------------------

alter table app.milestones          enable row level security;
alter table app.tasks               enable row level security;
alter table app.milestone_assignees enable row level security;
alter table app.plan_snapshots      enable row level security;
alter table app.date_change_requests enable row level security;
alter table app.client_delay_flags  enable row level security;
alter table app.studio_notes        enable row level security;
alter table app.milestone_templates enable row level security;
alter table app.template_milestones enable row level security;
alter table app.working_calendar    enable row level security;
alter table app.holidays            enable row level security;

alter table app.milestones          force row level security;
alter table app.tasks               force row level security;
alter table app.milestone_assignees force row level security;
alter table app.plan_snapshots      force row level security;
alter table app.date_change_requests force row level security;
alter table app.client_delay_flags  force row level security;
alter table app.studio_notes        force row level security;
alter table app.milestone_templates force row level security;
alter table app.template_milestones force row level security;
alter table app.working_calendar    force row level security;
alter table app.holidays            force row level security;

create policy owner_all on app.milestones          as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.tasks               as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.milestone_assignees as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.plan_snapshots      as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.date_change_requests as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.client_delay_flags  as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.studio_notes        as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.milestone_templates as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.template_milestones as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.working_calendar    as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.holidays            as permissive for all to xp_migrator using (true) with check (true);

-- Creating a project: the new row is not visible to the visibility function while it is being
-- inserted, so inserts get their own check (same studio, a role that reaches every project).
-- The application inserts with a client-generated id and no RETURNING.
create policy app_insert on app.projects as permissive for insert to xp_app
    with check (studio_id = (select app.current_studio_id()) and (select app.can_create_projects()));

-- Client-visible, project-scoped.
create policy app_visible on app.milestones as permissive for all to xp_app
    using (project_id in (select app.visible_project_ids()))
    with check (project_id in (select app.visible_project_ids()));
create policy app_visible on app.plan_snapshots as permissive for all to xp_app
    using (project_id in (select app.visible_project_ids()))
    with check (project_id in (select app.visible_project_ids()));
create policy app_visible on app.date_change_requests as permissive for all to xp_app
    using (project_id in (select app.visible_project_ids()))
    with check (project_id in (select app.visible_project_ids()));
create policy app_visible on app.studio_notes as permissive for all to xp_app
    using (project_id in (select app.visible_project_ids()))
    with check (project_id in (select app.visible_project_ids()));

-- Studio-only, project-scoped.
create policy app_studio_visible on app.tasks as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_studio_visible on app.milestone_assignees as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_studio_visible on app.client_delay_flags as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));

-- Studio-only, studio-wide.
create policy app_studio_only on app.milestone_templates as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()))
    with check ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()));
create policy app_studio_only on app.template_milestones as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()))
    with check ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()));
create policy app_studio_only on app.working_calendar as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()))
    with check ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()));
create policy app_studio_only on app.holidays as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()))
    with check ((select app.current_side()) = 'studio' and studio_id = (select app.current_studio_id()));

------------------------------------------------------------------------------------------
-- Grants (least privilege for xp_app)
------------------------------------------------------------------------------------------

grant insert (id, studio_id, client_company_id, code, name, job_type, round_limit,
              feedback_send_mode, created_at, updated_at) on app.projects to xp_app;
grant update (name, job_type, round_limit, feedback_send_mode, plan_status, delivered_at,
              archived_at, updated_at) on app.projects to xp_app;

grant select, insert, delete on app.milestones to xp_app;
grant update (position, name, kind, status, planned_start, planned_end, agreed_date, completed_at)
    on app.milestones to xp_app;
grant select, insert, delete on app.tasks to xp_app;
grant update (position, name, status, planned_start, planned_end, assignee_user_id) on app.tasks to xp_app;
grant select, insert, delete on app.milestone_assignees to xp_app;

grant select, insert on app.plan_snapshots to xp_app;
grant update (status, confirmed_by, confirmed_at) on app.plan_snapshots to xp_app;
grant select, insert on app.date_change_requests to xp_app;
grant update (status, decided_by, decided_at, decision_note) on app.date_change_requests to xp_app;
grant select, insert on app.client_delay_flags to xp_app;
grant select, insert on app.studio_notes to xp_app;

grant select, insert, delete on app.milestone_templates to xp_app;
grant select, insert, delete on app.template_milestones to xp_app;
grant select on app.working_calendar to xp_app;
grant update (working_weekdays, day_start, day_end) on app.working_calendar to xp_app;
grant select, insert, delete on app.holidays to xp_app;
