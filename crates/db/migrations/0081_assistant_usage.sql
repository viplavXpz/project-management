-- AI helper, Task 2.2 (design 5.3): what each person used of the helper, per IST day.
--
--  1. `app.assistant_usage`: one row per person and day, the messages sent and the Gemini tokens
--     they cost. A person counts and reads only their own rows; a holder of `settings.manage`
--     reads the whole studio's (Admin > System shows this month's use).
--  2. `app.assistant_studio_tokens(from, to)`: the studio's tokens between two days, for the
--     monthly cap, which everyone's messages share. A number only, never whose.
--  3. `app.assistant_claim_warning(month_start, now)`: marks the studio's settings as warned for
--     this month and says whether this call did it, so the 80% notice goes once per month even
--     when the person who crosses it may not change the settings.
--  4. The admin alert kind `assistant.budget` (appended, as notify::alerts::AlertKind::ALL).

------------------------------------------------------------------------------------------
-- 1. Usage
------------------------------------------------------------------------------------------

create table app.assistant_usage (
    studio_id  uuid not null references app.studios (id),
    user_id    uuid not null,
    -- The studio's calendar day (IST).
    day        date not null,
    messages   integer not null default 0 check (messages >= 0),
    tokens     bigint not null default 0 check (tokens >= 0),
    primary key (user_id, day),
    foreign key (user_id, studio_id) references app.users (id, studio_id)
);
create index assistant_usage_studio_day_idx on app.assistant_usage (studio_id, day);

alter table app.assistant_usage enable row level security;
alter table app.assistant_usage force row level security;
create policy owner_all on app.assistant_usage as permissive for all to xp_migrator
    using (true) with check (true);
-- The person's own rows.
create policy app_own_read on app.assistant_usage as permissive for select to xp_app
    using (user_id = (select app.current_user_id())
           and studio_id = (select app.current_studio_id()));
create policy app_own_insert on app.assistant_usage as permissive for insert to xp_app
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
create policy app_own_update on app.assistant_usage as permissive for update to xp_app
    using (user_id = (select app.current_user_id())
           and studio_id = (select app.current_studio_id()))
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
-- The whole studio's, for whoever manages the settings.
create policy app_manage_read on app.assistant_usage as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.current_user_has_studio_cap('settings.manage')));
grant select, insert, update on app.assistant_usage to xp_app;

------------------------------------------------------------------------------------------
-- 2. The studio's tokens
------------------------------------------------------------------------------------------

create function app.assistant_studio_tokens(p_from date, p_to date)
returns bigint
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(sum(u.tokens), 0)::bigint
    from app.assistant_usage u
    where u.studio_id = app.current_studio_id()
      and u.day between p_from and p_to
$$;

------------------------------------------------------------------------------------------
-- 3. The once-a-month notice
------------------------------------------------------------------------------------------

-- True when this call marked the studio's settings as warned (`warned_at` was empty or before
-- `p_month_start`); false when this month's notice was already claimed or there is no row.
create function app.assistant_claim_warning(p_month_start timestamptz, p_now timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_done boolean;
begin
    update app.assistant_settings s
    set warned_at = p_now
    where s.studio_id = app.current_studio_id()
      and (s.warned_at is null or s.warned_at < p_month_start)
    returning true into v_done;
    return coalesce(v_done, false);
end
$$;

revoke execute on function app.assistant_studio_tokens(date, date) from public;
revoke execute on function app.assistant_claim_warning(timestamptz, timestamptz) from public;
grant execute on function app.assistant_studio_tokens(date, date) to xp_app;
grant execute on function app.assistant_claim_warning(timestamptz, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 4. The alert kind
------------------------------------------------------------------------------------------

create or replace function app.notify_alert_kinds() returns text[]
language sql immutable
as $$
    select array[
        'site_down', 'disk_full', 'backup_failed', 'many_decisions_recorded',
        'email_paused', 'whatsapp_limit_near', 'delivery_failing', 'many_sign_in_failures',
        'site_recovered', 'disk_low', 'backup_missing', 'jobs_dead', 'tls_expiring',
        'archiver_failing', 'notifier_stalled', 'ops_test',
        'assistant.budget'
    ]::text[]
$$;
