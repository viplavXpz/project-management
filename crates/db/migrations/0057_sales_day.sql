-- Sales CRM, lane B (the rep's day): the top-up log, cover for leave, and their helpers.
--
-- * app.sales_topups: one row per rep and rep-local day; how many fresh leads the day's top-ups
--   gave, when the morning top-up ran, and when the rep last asked for more (the on-demand
--   top-up is limited to once in ten minutes). Written by the system context (the top-up job)
--   and by app.sales_day_ask_top_up (the rep's own ask).
-- * app.sales_cover: a rep covers an away colleague's due follow-ups, call-backs and retries
--   for some dates. Ownership never changes; the covering rep sees the covered rep's people that
--   fall due by the cover's end (app.sales_extra_person_ids(), whose body is replaced here).
-- * app.sales_holidays(from, to): the studio's holidays for any sales context (the system
--   context has no studio user, so app.studio_working_days does not answer it).
--
-- Every time is the caller's (no now() in a rule); created_at columns are bookkeeping.

------------------------------------------------------------------------------------------
-- Top-up log
------------------------------------------------------------------------------------------
create table app.sales_topups (
    studio_id  uuid not null references app.studios (id),
    rep_id     uuid not null,
    day        date not null,
    given      int not null default 0 check (given >= 0),
    ran_at     timestamptz null,
    morning_at timestamptz null,
    asked_at   timestamptz null,
    primary key (rep_id, day),
    foreign key (rep_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_topups_studio_idx on app.sales_topups (studio_id, day);

alter table app.sales_topups enable row level security;
alter table app.sales_topups force row level security;
create policy owner_all on app.sales_topups as permissive for all to xp_migrator using (true) with check (true);
-- Read: the rep their own, the sales lead and the system context all. Write: the system context.
create policy app_select on app.sales_topups as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or rep_id in (select app.sales_visible_owner_ids())));
create policy app_write on app.sales_topups as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and (select app.current_user_id()) is null and (select app.sales_sees_all()))
    with check (studio_id = (select app.sales_studio_id())
                and (select app.current_user_id()) is null and (select app.sales_sees_all()));
grant select, insert, update, delete on app.sales_topups to xp_app;

-- The context rep asks for more fresh leads on their day p_day at p_now. True (and the ask is
-- recorded) unless they asked less than ten minutes before.
create function app.sales_day_ask_top_up(p_day date, p_now timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_studio uuid := app.current_studio_id();
    v_n int;
begin
    if v_user is null or v_studio is null or not app.sales_has_cap('sales.use') then
        return false;
    end if;
    insert into app.sales_topups (studio_id, rep_id, day, asked_at)
    values (v_studio, v_user, p_day, p_now)
    on conflict (rep_id, day) do update set asked_at = excluded.asked_at
    where app.sales_topups.asked_at is null
       or app.sales_topups.asked_at <= p_now - interval '10 minutes';
    get diagnostics v_n = row_count;
    return v_n > 0;
end
$$;
revoke all on function app.sales_day_ask_top_up(date, timestamptz) from public;
grant execute on function app.sales_day_ask_top_up(date, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- Cover for leave
------------------------------------------------------------------------------------------
create table app.sales_cover (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    covered_rep  uuid not null,
    covering_rep uuid not null,
    from_on      date not null,
    to_on        date not null,
    -- The end of to_on in the covered rep's time zone (retries due before it are covered).
    until_at     timestamptz not null,
    active       boolean not null default false,
    created_by   uuid null,
    created_at   timestamptz not null,
    check (from_on <= to_on),
    check (covered_rep <> covering_rep),
    foreign key (covered_rep, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (covering_rep, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (created_by, studio_id) references app.users (id, studio_id)
);
create index sales_cover_covering_idx on app.sales_cover (covering_rep) where active;
create index sales_cover_studio_idx on app.sales_cover (studio_id, to_on);

alter table app.sales_cover enable row level security;
alter table app.sales_cover force row level security;
create policy owner_all on app.sales_cover as permissive for all to xp_migrator using (true) with check (true);
-- Read: the two reps of a cover, the sales lead and the system context. Write: sales.assign or
-- the system context (the daily tick).
create policy app_select on app.sales_cover as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or covered_rep in (select app.sales_visible_owner_ids())
                or covering_rep in (select app.sales_visible_owner_ids())));
create policy app_write on app.sales_cover as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_has_cap('sales.assign'))
                or ((select app.current_user_id()) is null and (select app.sales_sees_all()))))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_has_cap('sales.assign'))
                     or ((select app.current_user_id()) is null and (select app.sales_sees_all()))));
grant select, insert, update, delete on app.sales_cover to xp_app;

-- People p_rep covers today: people owned by the covered rep of an active cover of p_rep, not
-- closed, not parked, whose follow-up or retry falls due by the cover's end. Only for p_rep
-- themself or someone who sees all sales records.
create function app.sales_cover_person_ids(p_rep uuid) returns setof uuid
language sql stable security definer rows 10
set search_path = app, pg_temp
as $$
    select p.id
    from app.sales_cover c
    join app.sales_people p on p.studio_id = c.studio_id and p.owner_id = c.covered_rep
    where c.covering_rep = p_rep
      and c.active
      and c.studio_id = app.sales_studio_id()
      and (p_rep = app.current_user_id() or app.sales_sees_all())
      and p.lane <> 'closed'
      and p.parked_at is null
      and (p.follow_up_on <= c.to_on or p.next_try_at < c.until_at)
$$;
revoke all on function app.sales_cover_person_ids(uuid) from public;
grant execute on function app.sales_cover_person_ids(uuid) to xp_app;

-- Lane B's body (contract C1): the people the context user covers for an away colleague.
create or replace function app.sales_extra_person_ids() returns setof uuid
language sql stable security definer rows 10
set search_path = app, pg_temp
as $$
    select app.sales_cover_person_ids(app.current_user_id())
    where app.current_user_id() is not null
$$;

------------------------------------------------------------------------------------------
-- Holidays for any sales context
------------------------------------------------------------------------------------------
create function app.sales_holidays(p_from date, p_to date) returns setof date
language sql stable security definer
set search_path = app, pg_temp
as $$
    select h.on_date from app.holidays h
    where h.studio_id = app.sales_studio_id()
      and (app.sales_sees_all() or app.sales_has_cap('sales.use'))
      and h.on_date between p_from and p_to
    order by h.on_date
$$;
revoke all on function app.sales_holidays(date, date) from public;
grant execute on function app.sales_holidays(date, date) to xp_app;

------------------------------------------------------------------------------------------
-- Parked list (sales.assign reviews it, oldest first)
------------------------------------------------------------------------------------------
create index sales_people_parked_idx on app.sales_people (studio_id, parked_at, id)
    where parked_at is not null;
