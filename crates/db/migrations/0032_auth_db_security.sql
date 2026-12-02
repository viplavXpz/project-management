-- E2E fix round, batch FX1: sign-in throttles (SEC-1, SEC-2), capability-aware write policies
-- (DATA-2), narrower reads (DATA-5, DATA-6) and capability checks inside the privileged
-- definer functions (SEC-11).

------------------------------------------------------------------------------------------
-- SEC-1 / SEC-2: sign-in throttles (coordinator ruling, binding)
------------------------------------------------------------------------------------------
--
-- * Codes stay 6 digits.
-- * Wrong codes are also counted per identifier ACROSS browsers. From `p_slow_after` (10)
--   failures within the window, an attempt from a browser the person never signed in with must
--   wait after the last failure: 15 s, doubling with each further failure, at most 15 minutes
--   ('wait', with the seconds left). From `p_stop_after` (30) such browsers are refused for the
--   rest of the window ('capped'), and the person's Admins are alerted once per IST day. The
--   attempt that is refused is not counted. Decoy challenges count alike, so nothing reveals who
--   has an account.
-- * A browser that signed in successfully before carries a signed known-device cookie (90 days,
--   checked by the API). The API passes the user it names; when the challenge's identifier is
--   that user's email or phone, the cross-browser throttle does not apply to it. The
--   ceiling of 0030 (20 a day) still does, counted per device (XSEC-5): the cookie carries a
--   random device id inside its MAC, and the browser binding, which a browser may simply drop,
--   does not reset it.
-- * The cookie also carries the person's `known_device_gen`; a cookie of an older generation is
--   an unknown browser. It goes up when their sign-in lock is cleared, their sessions are ended or
--   their email or phone changes, so a copied cookie can be taken back.
-- * Code requests are limited per (identifier, browser) (3 per 15 minutes) under a looser
--   ceiling per identifier across browsers (10 per hour); a known device skips both and has its
--   own ceiling, the same 10 per hour, per (identifier, device) (the per-IP limit still applies to
--   everyone). Refused by the ceiling, the person's Admins are alerted
--   (once per IST day, shared with the wrong-code alert).
-- * An Admin's "Clear sign-in lock" now also forgets the code requests and the slowdown.

alter table app.otp_challenges add column last_failed_at timestamptz;
alter table app.otp_challenges add column known_device uuid;
alter table app.otp_send_log add column browser_binding bytea;
alter table app.otp_send_log add column known_device uuid;
alter table app.users add column known_device_gen integer not null default 0;
create index otp_send_log_browser_idx
    on app.otp_send_log (studio_id, identifier, browser_binding, sent_at);

-- What brought the person to the Admin alert: wrong codes (0030) or code requests (here).
alter table app.ops_sign_in_alerts
    add column kind text not null default 'wrong_codes'
        check (kind in ('wrong_codes', 'code_requests'));

-- Whether p_identifier is the email or phone of p_user, a person of p_studio who is not
-- deactivated, and p_gen is their current device generation (both as a verified known-device
-- cookie names them).
create function app.otp_identifier_is_user(p_studio uuid, p_identifier text, p_user uuid,
                                           p_gen integer)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p_user is not null and exists (
        select 1 from app.users u
        where u.id = p_user and u.studio_id = p_studio and u.status <> 'deactivated'
          and u.known_device_gen = p_gen
          and (lower(u.email::text) = lower(p_identifier) or u.phone = p_identifier))
$$;

-- The generation a new known-device cookie of p_user carries.
create function app.auth_known_device_gen(p_user uuid) returns integer
language sql stable security definer
set search_path = app, pg_temp
as $$ select u.known_device_gen from app.users u where u.id = p_user $$;

-- A changed email or phone starts a new generation.
create function app.bump_known_device_gen() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if (new.email, new.phone) is distinct from (old.email, old.phone) then
        new.known_device_gen := old.known_device_gen + 1;
    end if;
    return new;
end
$$;
create trigger users_known_device_gen before update of email, phone on app.users
    for each row execute function app.bump_known_device_gen();

-- Record the Admin alert for the person whose email or phone is p_identifier, once per IST day.
-- Returns the person when this call recorded it.
create function app.otp_record_alert(p_studio uuid, p_identifier text, p_now timestamptz,
                                     p_count bigint, p_kind text)
returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_alert uuid;
begin
    insert into app.ops_sign_in_alerts as a (studio_id, user_id, day, failures, at, kind)
    select p_studio, u.id, (p_now at time zone 'Asia/Kolkata')::date, greatest(p_count, 1)::integer,
           p_now, p_kind
    from app.users u
    where u.studio_id = p_studio
      and (lower(u.email::text) = lower(p_identifier) or u.phone = p_identifier)
    order by u.id
    limit 1
    on conflict do nothing
    returning a.user_id into v_alert;
    return v_alert;
end
$$;

-- Atomically check the send limits at p_now and, when within them, record a send from the
-- browser binding p_binding. p_known_user, p_known_device, p_known_gen: what the API's verified
-- known-device cookie names (or null). Returns (allowed, alert_user); alert_user is set when the per-identifier
-- ceiling refused and this is the first alert today for the person. p_ip null skips the
-- per-IP limit.
create function app.auth_otp_reserve_send(
    p_studio uuid, p_identifier text, p_ip inet, p_now timestamptz,
    p_binding bytea, p_known_user uuid, p_known_device uuid, p_known_gen integer,
    p_browser_window interval, p_browser_max integer,
    p_global_window interval, p_global_max integer,
    p_ip_window interval, p_ip_max integer
) returns table (allowed boolean, alert_user uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v_global bigint;
    v_device uuid;
begin
    -- Lock order as in 0002: identifier, then IP.
    perform pg_advisory_xact_lock(
        hashtextextended('xp_otp_identifier:' || p_studio::text || ':' || p_identifier, 0));
    if p_ip is not null then
        perform pg_advisory_xact_lock(
            hashtextextended('xp_otp_ip:' || p_studio::text || ':' || host(p_ip), 0));
    end if;

    if p_ip is not null and
       (select count(*) from app.otp_send_log l
        where l.studio_id = p_studio and l.ip = p_ip
          and l.sent_at > p_now - p_ip_window) >= p_ip_max then
        return query select false, null::uuid;
        return;
    end if;

    if app.otp_identifier_is_user(p_studio, p_identifier, p_known_user, p_known_gen)
       and p_known_device is not null then
        v_device := p_known_device;
        if (select count(*) from app.otp_send_log l
            where l.studio_id = p_studio and l.identifier = p_identifier
              and l.known_device = v_device
              and l.sent_at > p_now - p_global_window) >= p_global_max then
            return query select false, null::uuid;
            return;
        end if;
    else
        if (select count(*) from app.otp_send_log l
            where l.studio_id = p_studio and l.identifier = p_identifier
              and l.browser_binding = p_binding
              and l.sent_at > p_now - p_browser_window) >= p_browser_max then
            return query select false, null::uuid;
            return;
        end if;
        select count(*) into v_global from app.otp_send_log l
        where l.studio_id = p_studio and l.identifier = p_identifier
          and l.sent_at > p_now - p_global_window;
        if v_global >= p_global_max then
            return query select false,
                app.otp_record_alert(p_studio, p_identifier, p_now, v_global, 'code_requests');
            return;
        end if;
    end if;

    insert into app.otp_send_log (studio_id, identifier, ip, sent_at, browser_binding, known_device)
    values (p_studio, p_identifier, p_ip, p_now, p_binding, v_device);
    return query select true, null::uuid;
end
$$;

-- The wait after the n-th failure past the slowdown threshold (n = 0, 1, ...): 15 s doubling,
-- at most 15 minutes.
create function app.otp_slowdown_seconds(p_n bigint) returns integer
language sql immutable
set search_path = app, pg_temp
as $$
    select least(900, 15 * power(2, least(greatest(p_n, 0), 10)))::integer
$$;

-- One verification attempt at p_now with every sign-in throttle. Returns
--   ('ok', studio, identifier, channel, null, null): code and browser binding match; consumed;
--   ('capped', nulls): this browser (a known device: this device) has p_browser_max wrong codes for the identifier within
--      p_failure_window, or (an unknown browser) the identifier has p_stop_after across browsers;
--      nothing is counted or consumed;
--   ('wait', nulls, retry_after): an unknown browser past p_slow_after failures across browsers
--      tries before the slowdown after the last failure ran out; nothing counted;
--   ('failed', studio, identifier, null, alert_user, null): a wrong code (counted; the attempt
--      that reaches p_max_attempts burns the challenge); alert_user is set once per person and
--      IST day, by the failure that brings the identifier (every browser) to p_stop_after;
--   no row: unknown, consumed or expired challenge.
-- Run on the pool (autocommit).
create function app.auth_verify_otp(
    p_challenge_id uuid, p_code_hash bytea, p_browser_binding bytea, p_now timestamptz,
    p_max_attempts integer, p_browser_max integer, p_failure_window interval,
    p_known_user uuid, p_slow_after integer, p_stop_after integer,
    p_known_device uuid, p_known_gen integer
) returns table (outcome text, studio_id uuid, identifier text, channel text, alert_user uuid,
                 retry_after integer)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v app.otp_challenges%rowtype;
    v_attempts integer;
    v_total bigint;
    v_last timestamptz;
    v_until timestamptz;
    v_alert uuid;
    v_device uuid;
begin
    select * into v
    from app.otp_challenges c
    where c.id = p_challenge_id
      and c.consumed_at is null
    for update;
    if not found or v.expires_at <= p_now then
        return;
    end if;

    -- Serialise attempts on one identifier so concurrent guesses cannot pass the throttles.
    perform pg_advisory_xact_lock(
        hashtextextended('xp_otp_failures:' || v.studio_id::text || ':' || v.identifier, 0));
    if app.otp_failures_today(v.studio_id, v.identifier, p_now, p_failure_window,
                              p_browser_binding) >= p_browser_max then
        return query select 'capped'::text, null::uuid, null::text, null::text, null::uuid,
                            null::integer;
        return;
    end if;

    if app.otp_identifier_is_user(v.studio_id, v.identifier, p_known_user, p_known_gen)
       and p_known_device is not null then
        v_device := p_known_device;
        if (select coalesce(sum(c.failed_attempts), 0)
            from app.otp_challenges c
            where c.studio_id = v.studio_id and c.identifier = v.identifier
              and c.known_device = v_device
              and c.expires_at > p_now - p_failure_window) >= p_browser_max then
            return query select 'capped'::text, null::uuid, null::text, null::text, null::uuid,
                                null::integer;
            return;
        end if;
    else
        v_total := app.otp_failures_today(v.studio_id, v.identifier, p_now, p_failure_window,
                                          null);
        if v_total >= p_stop_after then
            return query select 'capped'::text, null::uuid, null::text, null::text, null::uuid,
                                null::integer;
            return;
        end if;
        if v_total >= p_slow_after then
            select max(c.last_failed_at) into v_last
            from app.otp_challenges c
            where c.studio_id = v.studio_id and c.identifier = v.identifier
              and c.expires_at > p_now - p_failure_window;
            v_until := v_last + make_interval(
                secs => app.otp_slowdown_seconds(v_total - p_slow_after));
            if v_last is not null and p_now < v_until then
                return query select 'wait'::text, null::uuid, null::text, null::text, null::uuid,
                    greatest(1, ceil(extract(epoch from (v_until - p_now))))::integer;
                return;
            end if;
        end if;
    end if;

    v_attempts := v.attempts + 1;
    if v.code_hash = p_code_hash and v.browser_binding = p_browser_binding then
        update app.otp_challenges c
        set attempts = v_attempts, consumed_at = p_now
        where c.id = v.id;
        return query select 'ok'::text, v.studio_id, v.identifier, v.channel, null::uuid,
                            null::integer;
        return;
    end if;

    update app.otp_challenges c
    set attempts = v_attempts,
        failed_attempts = c.failed_attempts + 1,
        last_failed_at = p_now,
        known_device = coalesce(v_device, c.known_device),
        consumed_at = case when v_attempts >= p_max_attempts then p_now end
    where c.id = v.id;

    -- The person stays limited (new browsers stopped for the day): tell the Admins, once.
    v_total := app.otp_failures_today(v.studio_id, v.identifier, p_now, p_failure_window, null);
    if v_total >= p_stop_after then
        v_alert := app.otp_record_alert(v.studio_id, v.identifier, p_now, v_total, 'wrong_codes');
    end if;
    return query select 'failed'::text, v.studio_id, v.identifier, null::text, v_alert,
                        null::integer;
end
$$;

-- 0030's lock clearing, which now also forgets the person's code requests and slowdown.
create or replace function app.auth_clear_sign_in_lock(p_user uuid) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_contacts text[];
    v_n integer;
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'clearing a sign-in lock needs users.manage' using errcode = '42501';
    end if;
    select array_remove(array[lower(u.email::text), lower(u.phone)], null) into v_contacts
    from app.users u where u.id = p_user and u.studio_id = v_studio;
    if not found then
        raise exception 'no such person' using errcode = '42501';
    end if;
    update app.otp_challenges c set failed_attempts = 0, last_failed_at = null
    where c.studio_id = v_studio and lower(c.identifier) = any(v_contacts)
      and (c.failed_attempts > 0 or c.last_failed_at is not null);
    get diagnostics v_n = row_count;
    delete from app.otp_send_log l
    where l.studio_id = v_studio and lower(l.identifier) = any(v_contacts);
    update app.users u set known_device_gen = u.known_device_gen + 1 where u.id = p_user;
    return v_n;
end
$$;

revoke all on function app.otp_identifier_is_user(uuid, text, uuid, integer) from public;
revoke all on function app.otp_record_alert(uuid, text, timestamptz, bigint, text) from public;
revoke all on function app.otp_slowdown_seconds(bigint) from public;
revoke all on function app.auth_known_device_gen(uuid) from public;
grant execute on function app.auth_known_device_gen(uuid) to xp_app;
revoke all on function app.bump_known_device_gen() from public;
grant execute on function app.bump_known_device_gen() to xp_app;
revoke all on function app.auth_otp_reserve_send(uuid, text, inet, timestamptz, bytea, uuid, uuid, integer, interval, integer, interval, integer, interval, integer) from public;
revoke all on function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer, integer, interval, uuid, integer, integer, uuid, integer) from public;
grant execute on function app.auth_otp_reserve_send(uuid, text, inet, timestamptz, bytea, uuid, uuid, integer, interval, integer, interval, integer, interval, integer) to xp_app;
grant execute on function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer, integer, interval, uuid, integer, integer, uuid, integer) to xp_app;

------------------------------------------------------------------------------------------
-- DATA-2: the database refuses the people and role writes the API refuses
------------------------------------------------------------------------------------------
--
-- Restrictive policies (combined with the permissive ones) on direct `xp_app` writes:
--   * users: insert / update / delete need users.manage (client invitations create users
--     through `app.invite_insert_user`, sign-in through the auth definer functions);
--   * studio_memberships: insert / update need users.manage;
--   * roles, role_capabilities: insert / update / delete need roles.manage;
--   * project_members: a client membership (role_id set) needs client.invite on the project;
--     a studio membership (role_id null) needs, on the project, task.assign, task.edit,
--     milestone.edit or schedule.edit (assignments give and end it), or users.manage
--     (deactivation ends it).
-- As in 0003, `current_user = 'xp_migrator'` is exempt (the owner, its definer functions, and
-- the dev/test bootstrap where xp_migrator is a member of xp_app).

-- Whether the context user holds p_cap on p_project, as domain::can() decides: a studio user
-- through their studio role (every project, or the projects they are an active member of); a
-- client user through the client role of their active membership of the project.
create function app.current_user_has_project_cap(p_project uuid, p_cap text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case app.current_side()
        when 'studio' then
            app.current_user_has_studio_cap(p_cap)
            and exists (select 1 from app.projects p
                        where p.id = p_project and p.studio_id = app.current_studio_id())
            and exists (
                select 1
                from app.studio_memberships m
                join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
                where m.user_id = app.current_user_id()
                  and (r.project_scope = 'all'
                       or exists (select 1 from app.project_members pm
                                  where pm.project_id = p_project
                                    and pm.user_id = m.user_id
                                    and pm.status = 'active')))
        when 'client' then exists (
            select 1
            from app.users u
            join app.project_members pm on pm.user_id = u.id and pm.studio_id = u.studio_id
            join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id
            join app.role_capabilities rc on rc.role_id = r.id and rc.cap_key = p_cap
            where u.id = app.current_user_id()
              and u.status = 'active'
              and u.side = 'client'
              and r.side = 'client'
              and pm.project_id = p_project
              and pm.status = 'active')
        else false
    end
$$;

-- Whether the context user may write the project membership (p_project, role p_role).
create function app.may_write_project_member(p_project uuid, p_role uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when p_role is not null then app.current_user_has_project_cap(p_project, 'client.invite')
        else coalesce(app.current_side() = 'studio', false) and (
            app.current_user_has_studio_cap('users.manage')
            or app.current_user_has_project_cap(p_project, 'task.assign')
            or app.current_user_has_project_cap(p_project, 'task.edit')
            or app.current_user_has_project_cap(p_project, 'milestone.edit')
            or app.current_user_has_project_cap(p_project, 'schedule.edit'))
    end
$$;

revoke all on function app.current_user_has_project_cap(uuid, text) from public;
revoke all on function app.may_write_project_member(uuid, uuid) from public;
grant execute on function app.current_user_has_project_cap(uuid, text) to xp_app;
grant execute on function app.may_write_project_member(uuid, uuid) to xp_app;

-- users
create policy app_cap_insert on app.users as restrictive for insert to xp_app
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('users.manage')));
create policy app_cap_update on app.users as restrictive for update to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('users.manage')))
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('users.manage')));
create policy app_cap_delete on app.users as restrictive for delete to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('users.manage')));

-- studio_memberships (no delete policy exists: nobody deletes them directly)
create policy app_cap_insert on app.studio_memberships as restrictive for insert to xp_app
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('users.manage')));
create policy app_cap_update on app.studio_memberships as restrictive for update to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('users.manage')))
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('users.manage')));

-- roles
create policy app_cap_insert on app.roles as restrictive for insert to xp_app
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('roles.manage')));
create policy app_cap_update on app.roles as restrictive for update to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('roles.manage')))
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('roles.manage')));
create policy app_cap_delete on app.roles as restrictive for delete to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('roles.manage')));

-- role_capabilities
create policy app_cap_insert on app.role_capabilities as restrictive for insert to xp_app
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('roles.manage')));
create policy app_cap_update on app.role_capabilities as restrictive for update to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('roles.manage')))
    with check (current_user = 'xp_migrator'
                or (select app.current_user_has_studio_cap('roles.manage')));
create policy app_cap_delete on app.role_capabilities as restrictive for delete to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('roles.manage')));

-- project_members
create policy app_cap_insert on app.project_members as restrictive for insert to xp_app
    with check (current_user = 'xp_migrator'
                or (select app.may_write_project_member(project_id, role_id)));
create policy app_cap_update on app.project_members as restrictive for update to xp_app
    using (current_user = 'xp_migrator' or (select app.may_write_project_member(project_id, role_id)))
    with check (current_user = 'xp_migrator'
                or (select app.may_write_project_member(project_id, role_id)));
create policy app_cap_delete on app.project_members as restrictive for delete to xp_app
    using (current_user = 'xp_migrator' or (select app.may_write_project_member(project_id, role_id)));

------------------------------------------------------------------------------------------
-- DATA-5: what clients read of company links and roles
------------------------------------------------------------------------------------------
--
-- * client_users: a client sees only the links of their own company (what inviting a
--   colleague checks), not every client's; writes are unchanged for the studio, and a client
--   may only link people to their own company.
-- * roles / role_capabilities: a client sees client roles and their capabilities only.

drop policy app_studio on app.client_users;
create policy app_select on app.client_users as permissive for select to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and ((select app.current_side()) = 'studio'
             or client_company_id in (select app.my_company_ids()))
    );
create policy app_insert on app.client_users as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and ((select app.current_side()) = 'studio'
             or client_company_id in (select app.my_company_ids()))
    );
create policy app_update on app.client_users as permissive for update to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio')
    with check (studio_id = (select app.current_studio_id())
                and (select app.current_side()) = 'studio');
create policy app_delete on app.client_users as permissive for delete to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio');

create policy app_client_roles_only on app.roles as restrictive for select to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_side()) = 'studio'
           or side = 'client');
create policy app_client_roles_only on app.role_capabilities as restrictive for select to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_side()) = 'studio'
           or role_id in (select r.id from app.roles r where r.side = 'client'));

------------------------------------------------------------------------------------------
-- DATA-6: assigned-scope studio users read only their projects' audit entries and
-- invitations
------------------------------------------------------------------------------------------
--
-- audit_events (studio side): entries of projects they can see, their own entries, and
-- everything for audit.view (the audit viewer) or users.manage (personal-data export).
-- invitations (studio side): those of projects they can see; studio invitations (no project)
-- and the rest for users.manage.

drop policy app_select on app.audit_events;
create policy app_select on app.audit_events as permissive for select to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and (select app.current_side()) = 'studio'
        and (actor_user_id = (select app.current_user_id())
             or project_id in (select app.visible_project_ids())
             or (select app.current_user_has_studio_cap('users.manage'))
             or (select app.current_user_has_studio_cap('audit.view')))
    );

drop policy app_studio on app.invitations;
create policy app_studio on app.invitations as permissive for all to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and (
            ((select app.current_side()) = 'studio'
             and (project_id in (select app.visible_project_ids())
                  or (select app.current_user_has_studio_cap('users.manage'))))
            or ((select app.current_side()) = 'client'
                and side = 'client' and project_id in (select app.visible_project_ids()))
        )
    )
    with check (
        studio_id = (select app.current_studio_id())
        and (
            ((select app.current_side()) = 'studio'
             and (project_id in (select app.visible_project_ids())
                  or (select app.current_user_has_studio_cap('users.manage'))))
            or ((select app.current_side()) = 'client'
                and side = 'client' and project_id in (select app.visible_project_ids()))
        )
    );

------------------------------------------------------------------------------------------
-- SEC-11: capability checks inside the privileged definer functions
------------------------------------------------------------------------------------------

-- Delete a never-signed-in invitee: users.manage (the API's check, now also the database's).
create or replace function app.admin_delete_invitee(p_user uuid) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if v_studio is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    if not app.current_user_has_studio_cap('users.manage') then
        raise exception 'deleting an invitee needs users.manage' using errcode = '42501';
    end if;
    perform 1 from app.users u
    where u.id = p_user and u.studio_id = v_studio and u.status = 'invited'
      and u.last_active_at is null
      and not exists (select 1 from app.invitations i
                      where i.user_id = u.id and i.accepted_at is not null)
      -- Someone who never got in cannot have invited anyone; refuse rather than orphan rows.
      and not exists (select 1 from app.invitations i where i.invited_by = u.id)
    for update;
    if not found then
        return false;
    end if;
    update app.tasks set assignee_user_id = null
    where assignee_user_id = p_user and studio_id = v_studio;
    delete from app.invitations where user_id = p_user and studio_id = v_studio;
    -- client_users, studio_memberships, project_members, milestone_assignees and sessions
    -- cascade.
    delete from app.users where id = p_user and studio_id = v_studio;
    return true;
end
$$;

-- End someone's sessions: one's own, or anyone's with users.manage.
create or replace function app.revoke_user_sessions(p_user_id uuid) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_count integer;
begin
    if v_studio is null then
        return 0;
    end if;
    if p_user_id is distinct from app.current_user_id()
       and not app.current_user_has_studio_cap('users.manage') then
        raise exception 'ending another person''s sessions needs users.manage'
            using errcode = '42501';
    end if;
    delete from app.sessions s
    where (s.user_id = p_user_id or s.preview_target_id = p_user_id)
      and s.studio_id = v_studio;
    get diagnostics v_count = row_count;
    -- Their browsers have to prove themselves again (XSEC-5).
    update app.users u set known_device_gen = u.known_device_gen + 1
    where u.id = p_user_id and u.studio_id = v_studio;
    return v_count;
end
$$;

-- A pending client invitation's role follows the member's: client.invite on the project.
create or replace function app.set_pending_invitation_role(p_project uuid, p_user uuid, p_role uuid)
returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_count  integer;
begin
    if v_studio is null or app.current_side() is distinct from 'studio'
       or not exists (select 1 from app.visible_project_ids() v where v = p_project)
       or not app.current_user_has_project_cap(p_project, 'client.invite')
       or not exists (select 1 from app.roles r
                      where r.id = p_role and r.studio_id = v_studio and r.side = 'client') then
        return 0;
    end if;
    update app.invitations i set role_id = p_role
    where i.project_id = p_project and i.user_id = p_user and i.studio_id = v_studio
      and i.side = 'client' and i.accepted_at is null and i.revoked_at is null;
    get diagnostics v_count = row_count;
    return v_count;
end
$$;

-- Assigned-scope memberships end with the last assignment: in the studio, for whoever may
-- change assignments on the project; for a client, only inside the decision's change window.
create or replace function app.release_unassigned(p_project uuid, p_users uuid[]) returns setof uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    update app.project_members pm set status = 'removed'
    where pm.project_id = p_project and pm.user_id = any(p_users)
      and pm.role_id is null and pm.status = 'active'
      and p_project in (select app.visible_project_ids())
      -- XSEC-8: recording the client's decision can remove the work too; whoever records it ends
      -- the access that went with it (only of people with no assignment left).
      and ((app.current_side() = 'studio'
            and (app.may_write_project_member(p_project, null)
                 or app.current_user_has_project_cap(p_project, 'client_decision.record')))
           or (app.current_side() = 'client' and app.change_window_open()))
      and not exists (select 1 from app.milestone_assignees a
                      where a.project_id = p_project and a.user_id = pm.user_id)
      and not exists (select 1 from app.tasks t
                      where t.project_id = p_project and t.assignee_user_id = pm.user_id)
    returning pm.user_id
$$;

-- Media removal: the studio needs an upload capability (or, for a brief, project.edit) on the
-- project, or to be the uploader.
create or replace function app.soft_delete_file(p_file uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_side text := app.current_side();
begin
    if v_user is null or v_side is null then
        return false;
    end if;
    update app.files f
    set deleted_at = p_at, deleted_by = v_user
    where f.id = p_file
      and f.studio_id = app.current_studio_id()
      and f.project_id in (select app.visible_project_ids())
      and f.deleted_at is null
      and ((v_side = 'studio'
            and (f.uploaded_by = v_user
                 or app.current_user_has_project_cap(f.project_id, 'version.upload')
                 or app.current_user_has_project_cap(f.project_id, 'final.upload')
                 or app.current_user_has_project_cap(f.project_id, 'brief.upload')
                 or app.current_user_has_project_cap(f.project_id, 'project.edit')))
           or (v_side = 'client' and f.purpose = 'brief' and f.uploaded_by = v_user))
      and not exists (
          select 1
          from app.version_items vi
          join app.versions v on v.id = vi.version_id
          where vi.file_id = f.id and v.deleted_at is null
      );
    return found;
end
$$;

create or replace function app.soft_delete_version(p_version uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    update app.versions v
    set deleted_at = p_at, deleted_by = v_user, updated_at = p_at
    where v.id = p_version
      and v.studio_id = app.current_studio_id()
      and v.project_id in (select app.visible_project_ids())
      and (app.current_user_has_project_cap(v.project_id, 'version.upload')
           or app.current_user_has_project_cap(v.project_id, 'final.upload'))
      and v.deleted_at is null
      and not v.ever_shared
      and not v.ever_released;
    return found;
end
$$;

create or replace function app.soft_delete_slot(p_slot uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    update app.slots s
    set deleted_at = p_at, deleted_by = v_user
    where s.id = p_slot
      and s.studio_id = app.current_studio_id()
      and s.project_id in (select app.visible_project_ids())
      and (app.current_user_has_project_cap(s.project_id, 'version.upload')
           or app.current_user_has_project_cap(s.project_id, 'final.upload'))
      and s.deleted_at is null
      and not exists (
          select 1
          from app.version_items vi
          join app.versions v on v.id = vi.version_id
          where vi.slot_id = s.id
            and (v.deleted_at is null or v.ever_shared or v.ever_released)
      );
    return found;
end
$$;
