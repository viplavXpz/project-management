-- Sales CRM, Wave 0 Task 2 (contract C2): studio and per-rep settings, and the sales live
-- topics (moved here from 0055: the shared functions of Task 2 already send hints).
-- Each lane owns its keys and their defaults in code (domain::sales::settings::SettingKey).

create table app.sales_settings (
    studio_id  uuid not null references app.studios (id),
    key        text not null check (key ~ '^[a-z_]+\.[a-z_]+$'),
    value      jsonb not null,
    updated_by uuid null,
    updated_at timestamptz not null default now(),
    primary key (studio_id, key),
    foreign key (updated_by, studio_id) references app.users (id, studio_id)
);

create table app.sales_rep_settings (
    studio_id  uuid not null references app.studios (id),
    user_id    uuid not null,
    key        text not null check (key ~ '^[a-z_]+\.[a-z_]+$'),
    value      jsonb not null,
    updated_at timestamptz not null default now(),
    primary key (user_id, key),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_rep_settings_studio_idx on app.sales_rep_settings (studio_id, key);

alter table app.sales_settings enable row level security;
alter table app.sales_settings force row level security;
alter table app.sales_rep_settings enable row level security;
alter table app.sales_rep_settings force row level security;
create policy owner_all on app.sales_settings     as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_rep_settings as permissive for all to xp_migrator using (true) with check (true);

-- Studio settings: every sales user reads; sales.settings (or the system context) writes.
create policy app_select on app.sales_settings as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_settings as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_has_cap('sales.settings'))
                or ((select app.current_user_id()) is null and (select app.sales_sees_all()))))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_has_cap('sales.settings'))
                     or ((select app.current_user_id()) is null and (select app.sales_sees_all()))));

-- Rep settings: the rep reads (and writes) their own; the sales lead and the system context
-- read and write everyone's.
create policy app_all on app.sales_rep_settings as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or user_id in (select app.sales_visible_owner_ids())))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all()) or user_id in (select app.sales_visible_owner_ids())));

grant select, insert, update, delete on app.sales_settings to xp_app;
grant select, insert, update, delete on app.sales_rep_settings to xp_app;

-- The studio's sales reps: active users whose sales grant holds sales.use (Admin, who holds
-- the caps through the studio role, is not a rep). For any sales user and the system context;
-- definer because users and grants are read for colleagues and in the system context.
create function app.sales_reps(p_studio uuid)
returns table (user_id uuid, name text, email text, is_lead boolean, time_zone text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.display_name, u.email::text,
           exists (select 1 from app.role_capabilities rc
                   where rc.role_id = g.role_id and rc.cap_key = 'sales.see_all'),
           (select s.value ->> 'time_zone' from app.sales_rep_settings s
            where s.user_id = u.id and s.key = 'day.rep')
    from app.sales_grants g
    join app.users u on u.id = g.user_id and u.studio_id = g.studio_id
    where g.studio_id = p_studio
      and p_studio = app.sales_studio_id()
      and (app.sales_sees_all() or app.sales_has_cap('sales.use'))
      and u.status = 'active'
      and exists (select 1 from app.role_capabilities rc
                  where rc.role_id = g.role_id and rc.cap_key = 'sales.use')
    order by u.display_name, u.id
$$;
revoke all on function app.sales_reps(uuid) from public;
grant execute on function app.sales_reps(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- Live topics and the sales audience
------------------------------------------------------------------------------------------
alter table app.live_events drop constraint live_events_topic_check;
alter table app.live_events add constraint live_events_topic_check check (topic in (
    'project', 'planning', 'schedule', 'versions', 'comments', 'review',
    'history', 'work', 'notices', 'access',
    'sales_today', 'sales_inbox', 'sales_person', 'sales_calls', 'sales_board'));
alter table app.live_events drop constraint live_events_audience_check;
alter table app.live_events add constraint live_events_audience_check check (
    audience in ('studio', 'client', 'both', 'user', 'sales_all'));
-- sales_all carries sales topics only; a sales topic goes to one user or to sales_all and never
-- names a project.
alter table app.live_events add constraint live_events_sales_audience check (
    (audience <> 'sales_all' or topic like 'sales\_%')
    and (topic not like 'sales\_%' or (project_id is null and audience in ('user', 'sales_all'))));

-- A hint in the caller's sales context: to one user (p_user) or, with p_user null, to the
-- sales_all audience. Ids only.
create function app.sales_live_hint(p_user uuid, p_topic text, p_subject uuid) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
begin
    if v_studio is null then
        raise exception 'no sales context' using errcode = '42501';
    end if;
    if p_topic not like 'sales\_%' then
        raise exception 'not a sales topic: %', p_topic using errcode = '22023';
    end if;
    insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id)
    values (v_studio, null, case when p_user is null then 'sales_all' else 'user' end,
            p_user, p_topic, p_subject)
    on conflict do nothing;
    perform pg_notify('xp_live', '');
end
$$;

revoke all on function app.sales_live_hint(uuid, text, uuid) from public;
grant execute on function app.sales_live_hint(uuid, text, uuid) to xp_app;
