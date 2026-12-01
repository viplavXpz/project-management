-- Plan 7 gate fixes (fix round A). Nothing here references objects of 0026/0027 (Plan 6) or
-- 0030/0031 (Plan 8).
--
--  1. notify_outbox.retry_after: a row that failed is retried after a backoff (C-10).
--  2. app.notify_unsubscribe answers why it refused: 'ok' | 'not_found' | 'last_channel', and
--     applies the settings page's reachability rule to the last channel (P-7).
--  3. app.notify_apply_provider_event: at most 20 forwarded replies per number and hour (S-5).
--  4. app.notify_notice_target also says whether the notice's recipient is on the caller's side
--     (S-6: another person's notice opens only for the same side).
--  5. app.notify_recent_alerts: the admin page's recent alerts (P-9).
--  6. A deleted session (sign-out) emits an access hint, so open live streams end at once (S-9).
--  7. task.created joins the announced audit actions (QA-6: a task created with an assignee).

------------------------------------------------------------------------------------------
-- 1. Outbox retry backoff
------------------------------------------------------------------------------------------

alter table app.notify_outbox add column retry_after timestamptz null;

------------------------------------------------------------------------------------------
-- 2. One-click unsubscribe with the settings page's rule
------------------------------------------------------------------------------------------

drop function app.notify_unsubscribe(uuid, text, text);

-- Mute one category on one channel for a person (the API verified the token). Answers:
--   'ok'           muted (or already muted);
--   'not_found'    unknown or inactive person, unknown category or channel, admin alerts;
--   'last_channel' recorded_for_you whose other channel cannot reach the person now: it is
--                  off, or (email) there is no address or it is suppressed, or (WhatsApp)
--                  there is no number or the person opted out. The same rule as the settings
--                  page's switch (PUT /api/me/notify/prefs).
create function app.notify_unsubscribe(p_user uuid, p_category text, p_channel text)
returns text
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_email  public.citext;
    v_phone  text;
    v_other  text := case p_channel when 'email' then 'whatsapp' else 'email' end;
    v_on     boolean;
    v_works  boolean;
    f        app.notify_profiles%rowtype;
begin
    if p_channel not in ('email', 'whatsapp') or p_category not in (
        'reviews', 'plans_dates', 'rounds', 'delivery', 'recorded_for_you', 'studio_notes',
        'reminders', 'feedback', 'client_answers', 'my_work', 'team_recorded',
        'client_delays', 'clashes', 'digest') then
        return 'not_found';
    end if;
    select u.studio_id, u.email, u.phone into v_studio, v_email, v_phone
    from app.users u where u.id = p_user and u.status = 'active';
    if v_studio is null then
        return 'not_found';
    end if;
    if p_category = 'recorded_for_you' then
        select coalesce((select p.enabled from app.notify_prefs p
                         where p.user_id = p_user and p.category = p_category
                           and p.channel = v_other), true)
        into v_on;
        select * into f from app.notify_profiles where user_id = p_user;
        if v_other = 'email' then
            v_works := v_email is not null
                and (f.email_suppressed_at is null
                     or (f.email_suppressed_address is not null
                         and f.email_suppressed_address operator(public.<>) v_email));
        else
            v_works := v_phone is not null and f.whatsapp_opted_out_at is null;
        end if;
        if not (v_on and coalesce(v_works, false)) then
            return 'last_channel';
        end if;
    end if;
    insert into app.notify_prefs (user_id, studio_id, category, channel, enabled, updated_at)
    values (p_user, v_studio, p_category, p_channel, false, now())
    on conflict (user_id, category, channel) do update set enabled = false, updated_at = now();
    return 'ok';
end
$$;

revoke execute on function app.notify_unsubscribe(uuid, text, text) from public;
grant execute on function app.notify_unsubscribe(uuid, text, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3. Provider events: inbound replies rate-limited per number
------------------------------------------------------------------------------------------

-- As 0028, plus: an inbound reply from a number that already sent 20 in the hour before p_at
-- is recorded but not forwarded (returns false).
create or replace function app.notify_apply_provider_event(
    p_provider text, p_message_id text, p_kind text, p_code text, p_at timestamptz,
    p_data jsonb default '{}'::jsonb)
returns boolean
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_send   app.notify_sends%rowtype;
    v_studio uuid;
    v_users  jsonb;
    v_n      integer;
    v_recent integer;
begin
    if p_provider not in ('ses', 'meta') or p_kind !~ '^[a-z_]+$' or p_at is null then
        raise exception 'invalid provider event' using errcode = '22023';
    end if;
    if p_message_id is not null then
        select * into v_send from app.notify_sends s
        where s.provider_message_id = p_message_id
        order by s.created_at desc limit 1
        for update;
    end if;
    v_studio := coalesce(v_send.studio_id, app.auth_single_studio_id());

    if p_kind = 'inbound' then
        -- Serialise one number's replies, so a burst cannot all pass the count at once.
        perform pg_advisory_xact_lock(hashtextextended('notify_inbound:' || coalesce(p_data ->> 'from', ''), 0));
        select count(*) into v_recent from app.notify_provider_events e
        where e.provider = p_provider and e.kind = 'inbound'
          and e.data ->> 'from' = p_data ->> 'from'
          and e.at > p_at - interval '1 hour' and e.at <= p_at;
    end if;

    insert into app.notify_provider_events (studio_id, provider, message_id, kind, code, data, at)
    values (v_studio, p_provider, p_message_id, p_kind, left(p_code, 100),
            case when p_kind = 'inbound' then coalesce(p_data, '{}'::jsonb) else '{}'::jsonb end,
            p_at);

    if p_kind = 'inbound' then
        if v_recent >= 20 then
            return false;
        end if;
        select coalesce(jsonb_agg(u.id order by u.id), '[]'::jsonb) into v_users
        from app.users u
        where u.studio_id = v_studio and u.phone = (p_data ->> 'from') and u.status = 'active';
        insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key)
        values (v_studio, 'inbound', 'whatsapp.inbound',
                coalesce(p_data, '{}'::jsonb) || jsonb_build_object('users', v_users),
                p_at, 'inbound:' || coalesce(p_message_id, gen_random_uuid()::text))
        on conflict (studio_id, dedupe_key) do nothing;
        get diagnostics v_n = row_count;
        if v_n > 0 then
            perform pg_notify('xp_notify', '');
        end if;
        return v_n > 0;
    end if;

    if v_send.id is null then
        return false;
    end if;
    if p_kind in ('delivered', 'delivery', 'read') and v_send.status in ('sent', 'delivered') then
        update app.notify_sends
        set status = 'delivered', delivered_at = coalesce(delivered_at, p_at), updated_at = now()
        where id = v_send.id;
    elsif (p_kind = 'failed' or (p_kind = 'bounce' and p_code = 'permanent'))
          and v_send.status in ('sent', 'delivered') then
        update app.notify_sends
        set status = 'failed', last_error = case when p_kind = 'bounce' then 'bounce'
                                                 else left(coalesce(p_code, 'failed'), 500) end,
            payload = null, final_at = p_at, updated_at = now()
        where id = v_send.id;
        if p_provider = 'meta' and p_code = '131026' then
            insert into app.notify_profiles (user_id, studio_id, whatsapp_unreachable_at, whatsapp_unreachable_phone)
            select u.id, u.studio_id, p_at, u.phone from app.users u where u.id = v_send.user_id
            on conflict (user_id) do update
                set whatsapp_unreachable_at = excluded.whatsapp_unreachable_at,
                    whatsapp_unreachable_phone = excluded.whatsapp_unreachable_phone,
                    updated_at = now();
        end if;
    end if;
    return true;
end
$$;

create index notify_provider_events_inbound_idx on app.notify_provider_events
    (provider, (data ->> 'from'), at) where kind = 'inbound';

------------------------------------------------------------------------------------------
-- 4. Notice targets: the recipient's side
------------------------------------------------------------------------------------------

drop function app.notify_notice_target(uuid);

-- Where a notice leads, for /n/{id}: the target path, its project, whether the caller is the
-- recipient, and whether the recipient is on the caller's side. Any notice of the caller's
-- studio; no title or body.
create function app.notify_notice_target(p_id uuid)
returns table (target text, project_id uuid, mine boolean, same_side boolean)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select n.target, n.project_id, n.user_id = app.current_user_id(),
           coalesce((select r.side = c.side from app.users r, app.users c
                     where r.id = n.user_id and c.id = app.current_user_id()), false)
    from app.notifications n
    where n.id = p_id and n.studio_id = app.current_studio_id()
$$;

revoke execute on function app.notify_notice_target(uuid) from public;
grant execute on function app.notify_notice_target(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 5. Recent admin alerts
------------------------------------------------------------------------------------------

-- The context studio's latest admin alerts (kind, title, detail, when), newest first, for
-- active studio people (the API checks settings.manage or users.manage). Nothing else of the
-- outbox is readable by xp_app.
create function app.notify_recent_alerts(p_limit integer)
returns table (kind text, title text, detail text, at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select o.action, coalesce(o.data ->> 'title', ''), coalesce(o.data ->> 'detail', ''), o.at
    from app.notify_outbox o
    where o.studio_id = app.current_studio_id() and o.source = 'alert'
      and app.notify_context_is_studio()
    order by o.at desc, o.id desc
    limit greatest(least(coalesce(p_limit, 20), 100), 0)
$$;

revoke execute on function app.notify_recent_alerts(integer) from public;
grant execute on function app.notify_recent_alerts(integer) to xp_app;

------------------------------------------------------------------------------------------
-- 6. Sign-out ends live streams at once
------------------------------------------------------------------------------------------

-- A deleted session (sign-out, an Admin ending a preview, the expiry sweep) tells its user's
-- open streams (and, for a preview, the previewed person's) to re-check at once; the re-check
-- finds the session gone and ends the stream.
create function app.live_session_gone() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id)
    select distinct o.studio_id, null::uuid, 'user', u, 'access', null::uuid
    from old_rows o
    cross join lateral (values (o.user_id), (o.preview_target_id)) v (u)
    where u is not null
    on conflict do nothing;
    perform pg_notify('xp_live', '');
    return null;
end
$$;

create trigger sessions_live_del after delete on app.sessions
    referencing old table as old_rows
    for each statement execute function app.live_session_gone();

revoke execute on function app.live_session_gone() from public;
grant execute on function app.live_session_gone() to xp_app, xp_worker, xp_notifier;

------------------------------------------------------------------------------------------
-- 7. QA-6: a task created with an assignee is announced (Planning page)
------------------------------------------------------------------------------------------

-- (= domain::notify::catalogue::AUDIT_ACTIONS)
create or replace function app.notify_audit_actions() returns text[]
language sql immutable
as $$
    select array[
        'comment.assigned',
        'date_change.approved',
        'date_change.declined',
        'date_change.requested',
        'delay_flag.created',
        'extra_round.requested',
        'items.approved',
        'milestone.assigned',
        'milestone.updated',
        'plan.confirmed',
        'plan.sent',
        'round.not_counted',
        'round.sent',
        'studio_note.posted',
        'task.created',
        'task.updated',
        'version.approved',
        'version.shared'
    ]::text[]
$$;

------------------------------------------------------------------------------------------
-- Final merge: the client "Progress" category is gone (gate ruling S2-R3: MilestoneDone is
-- dropped, so nothing is ever filed under it). `milestone.status` left the audit list above.
------------------------------------------------------------------------------------------

delete from app.notify_prefs where category = 'progress';
update app.notifications set category = null where category = 'progress';

alter table app.notify_prefs drop constraint notify_prefs_category_check;
alter table app.notify_prefs add constraint notify_prefs_category_check check (category in (
    'reviews', 'plans_dates', 'rounds', 'delivery', 'recorded_for_you', 'studio_notes',
    'reminders', 'feedback', 'client_answers', 'my_work', 'team_recorded', 'client_delays',
    'clashes', 'digest', 'admin_alerts'));

alter table app.notifications drop constraint notifications_category_check;
alter table app.notifications add constraint notifications_category_check check (category in (
    'reviews', 'plans_dates', 'rounds', 'delivery', 'recorded_for_you', 'studio_notes',
    'reminders', 'feedback', 'client_answers', 'my_work', 'team_recorded', 'client_delays',
    'clashes', 'digest', 'admin_alerts'));

------------------------------------------------------------------------------------------
-- Final merge (Plan 7 x 8): Plan 8's sign-in alert is an Admin alert kind (appended; the
-- order is notify::alerts::AlertKind::ALL).
------------------------------------------------------------------------------------------

create or replace function app.notify_alert_kinds() returns text[]
language sql immutable
as $$
    select array[
        'site_down', 'disk_full', 'backup_failed', 'many_decisions_recorded',
        'email_paused', 'whatsapp_limit_near', 'delivery_failing', 'many_sign_in_failures'
    ]::text[]
$$;

------------------------------------------------------------------------------------------
-- Final merge (Plan 6 x 7): the notifier's read of a project's client contact. Plan 6's
-- `app.project_contact()` is the client's read (name and email, inside the caller's visible
-- projects); the notifier has no user context and needs the person, so this is its studio-side
-- twin with the same eligibility (studio-wide role holding studio_note.post, active, not a
-- freelancer) and reach rules. Used for the email Reply-To and as the first recipient of a
-- client's WhatsApp reply.
------------------------------------------------------------------------------------------

create function app.notify_project_contact(p_project uuid)
returns table (user_id uuid, email text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.email::text
    from app.projects p
    join app.users u on u.id = p.contact_user_id and u.studio_id = p.studio_id
    where p.id = p_project
      and app.contact_eligible_raw(u.id, p.studio_id)
      and app.contact_reaches_raw(u.id, p.id)
$$;
revoke all on function app.notify_project_contact(uuid) from public;
grant execute on function app.notify_project_contact(uuid) to xp_notifier;

------------------------------------------------------------------------------------------
-- Final merge (Plan 7 x 8, contract C7-3): a person's notification data in Plan 8's export
-- and erasure. Both run as xp_app inside the acting Admin's context and need users.manage in
-- the person's studio (as app.privacy_erase_user). Message text never leaves: the export has
-- metadata only, and erasure deletes the rows that hold text.
------------------------------------------------------------------------------------------

-- A number that opted out of WhatsApp, kept after its person was erased: only a SHA-256 of
-- the E.164 number, so the number is never messaged again (whoever has it next).
create table app.notify_whatsapp_tombstones (
    studio_id    uuid not null references app.studios (id),
    phone_sha256 text not null check (phone_sha256 ~ '^[0-9a-f]{64}$'),
    at           timestamptz not null,
    primary key (studio_id, phone_sha256)
);
alter table app.notify_whatsapp_tombstones enable row level security;
alter table app.notify_whatsapp_tombstones force row level security;
create policy owner_all on app.notify_whatsapp_tombstones as permissive for all
    to xp_migrator using (true) with check (true);
create policy notifier_select on app.notify_whatsapp_tombstones as permissive for select
    to xp_notifier using (true);
grant select on app.notify_whatsapp_tombstones to xp_notifier;

create function app.notify_phone_hash(p_phone text) returns text
language sql immutable
set search_path = app, pg_temp
as $$
    select encode(sha256(convert_to(p_phone, 'UTF8')), 'hex')
$$;
revoke all on function app.notify_phone_hash(text) from public;
grant execute on function app.notify_phone_hash(text) to xp_app, xp_notifier;

create function app.notify_person_data(p_user uuid) returns jsonb
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'personal data needs users.manage' using errcode = '42501';
    end if;
    if not exists (select 1 from app.users u where u.id = p_user and u.studio_id = v_studio) then
        raise exception 'no such person' using errcode = '42501';
    end if;
    return jsonb_build_object(
        'preferences', coalesce((
            select jsonb_agg(jsonb_build_object('category', p.category, 'channel', p.channel,
                                                'enabled', p.enabled) order by p.category, p.channel)
            from app.notify_prefs p where p.user_id = p_user), '[]'::jsonb),
        'time_zone', (select f.time_zone from app.notify_profiles f where f.user_id = p_user),
        'whatsapp', (
            select jsonb_build_object('informed_at', f.whatsapp_informed_at,
                                      'opted_out_at', f.whatsapp_opted_out_at,
                                      'opted_out_source', f.whatsapp_opt_out_source)
            from app.notify_profiles f where f.user_id = p_user),
        'email_suppressed', (
            select jsonb_build_object('at', f.email_suppressed_at,
                                      'reason', f.email_suppressed_reason)
            from app.notify_profiles f
            where f.user_id = p_user and f.email_suppressed_at is not null),
        'consent', coalesce((
            select jsonb_agg(jsonb_build_object('event', c.event, 'source', c.source, 'at', c.at)
                             order by c.at, c.id)
            from app.whatsapp_consent c where c.user_id = p_user), '[]'::jsonb),
        'deliveries', coalesce((
            select jsonb_agg(jsonb_build_object('event', s.event, 'channel', s.channel,
                                                'category', s.category, 'status', s.status,
                                                'created_at', s.created_at, 'sent_at', s.sent_at,
                                                'delivered_at', s.delivered_at)
                             order by s.created_at, s.id)
            from app.notify_sends s
            where s.user_id = p_user and s.created_at > now() - interval '90 days'), '[]'::jsonb),
        'notices', coalesce((
            select jsonb_agg(jsonb_build_object('event', n.event, 'category', n.category,
                                                'created_at', n.created_at, 'read_at', n.read_at)
                             order by n.created_at, n.id)
            from app.notifications n where n.user_id = p_user), '[]'::jsonb)
    );
end
$$;
revoke all on function app.notify_person_data(uuid) from public;
grant execute on function app.notify_person_data(uuid) to xp_app;

create function app.notify_forget_person(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_phone  text;
    v_out    timestamptz;
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'erasure needs users.manage' using errcode = '42501';
    end if;
    if p_user = app.current_user_id() then
        raise exception 'cannot erase oneself' using errcode = '42501';
    end if;
    select u.phone into v_phone from app.users u where u.id = p_user and u.studio_id = v_studio;
    if not found then
        raise exception 'no such person' using errcode = '42501';
    end if;
    select f.whatsapp_opted_out_at into v_out from app.notify_profiles f where f.user_id = p_user;
    if v_phone is not null and v_out is not null then
        insert into app.notify_whatsapp_tombstones (studio_id, phone_sha256, at)
        values (v_studio, app.notify_phone_hash(v_phone), p_at)
        on conflict do nothing;
    end if;
    if v_phone is not null then
        delete from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'inbound' and o.data ->> 'from' = v_phone;
    end if;
    delete from app.notify_sends s where s.user_id = p_user;
    delete from app.notifications n where n.user_id = p_user;
    delete from app.notify_prefs p where p.user_id = p_user;
    delete from app.notify_profiles f where f.user_id = p_user;
    -- whatsapp_consent is append-only (the consent record) and holds no contact value.
end
$$;
revoke all on function app.notify_forget_person(uuid, timestamptz) from public;
grant execute on function app.notify_forget_person(uuid, timestamptz) to xp_app;
