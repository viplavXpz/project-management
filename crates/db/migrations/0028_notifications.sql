-- Plan 7: notifications, live updates, reminders and the daily digest. All of Plan 7's schema
-- (Plan 4's Foundation pattern); the gate's fixes go in 0029. Nothing here references objects
-- of 0026/0027 (Plan 6) or 0030/0031 (Plan 8).
--
--  1. Role check: xp_notifier (the notification service) must exist.
--  2. app.notify_try_uuid: a uuid or null, never an error.
--  3. Tables: the outbox, in-app notices, sends, profiles, preferences, WhatsApp consent,
--     channel state, provider events, live hints (+ the prune watermark).
--  4. Producer triggers (D1): catalogue audit actions and every history row are copied into the
--     outbox in the business transaction. They interpret nothing and never raise on odd data.
--  5. Live hint triggers (D22): statement-level, three per table, one hint row per
--     (project, audience, topic, subject) and transaction. Hints carry ids only.
--  6. app.live_read: the gap-free transaction-horizon reader (D23).
--  7. app.notify_raise_alert: the admin-alert entry point (Plan 8 contract).
--  8. Definer functions for writes without a signed-in user (unsubscribe, provider webhooks)
--     and the narrow xp_app helpers (notice link target, test message).
--  9. Row-level security.
-- 10. Grants (xp_app, xp_notifier, xp_worker).
-- 11. The two new capabilities for the built-in roles.
-- 12. idle_in_transaction_session_timeout for xp_app: already 30 s on every runtime connection
--     (db::pool), so no role setting is needed (xp_migrator could not set one anyway).

------------------------------------------------------------------------------------------
-- 1. Role check
------------------------------------------------------------------------------------------

do $$
begin
    if not exists (select 1 from pg_roles where rolname = 'xp_notifier') then
        raise exception 'role xp_notifier is missing: run scripts/test-db.ps1, scripts/dev-db.ps1 or deploy/roles/add-notifier-role.sql'
            using errcode = 'P0001';
    end if;
end
$$;

grant usage on schema app to xp_notifier;

------------------------------------------------------------------------------------------
-- 2. notify_try_uuid
------------------------------------------------------------------------------------------

-- A uuid from text, or null when the text is not one. Never raises (D1: a notification bug
-- must never block a business write).
create function app.notify_try_uuid(p text) returns uuid
language plpgsql immutable
set search_path = app, pg_temp
as $$
begin
    if p is null
       or p !~ '^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$' then
        return null;
    end if;
    return p::uuid;
end
$$;

------------------------------------------------------------------------------------------
-- 3. Tables
------------------------------------------------------------------------------------------

-- What happened, written in the business transaction (or by a scanner, an alert, the test
-- message or an inbound WhatsApp reply). The notifier claims rows (`for update skip locked`,
-- a lease fenced by `lease_token`) and fans each out once.
create table app.notify_outbox (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    source           text not null check (source in ('audit', 'history', 'scan', 'alert', 'test', 'inbound')),
    -- audit_events.id (as text) or project_history.id; null for the other sources.
    source_id        text null,
    -- The audit action, the history kind, or the scan/alert/test/inbound key.
    action           text not null,
    -- data.project, else target_id when the audit target is a project; history: project_id.
    -- Null when unknown (the fan-out resolves it from the subject).
    project_id       uuid null,
    actor_id         uuid null,
    -- History rows only.
    actor_side       text null check (actor_side in ('client', 'studio')),
    -- History: on_behalf_id; audit: data.on_behalf.id when present.
    on_behalf_id     uuid null,
    subject_type     text null,
    subject_id       uuid null,
    data             jsonb not null default '{}'::jsonb,
    -- The business instant (the injected clock), never now().
    at               timestamptz not null,
    -- Scanners and alerts: re-running a scan is harmless.
    dedupe_key       text null check (dedupe_key is null or length(dedupe_key) between 1 and 300),
    status           text not null default 'pending' check (status in ('pending', 'leased', 'done')),
    lease_token      uuid null,
    lease_expires_at timestamptz null,
    attempts         integer not null default 0 check (attempts >= 0),
    last_error       text null check (last_error is null or length(last_error) <= 2000),
    created_at       timestamptz not null default now(),
    done_at          timestamptz null,
    unique (studio_id, dedupe_key),
    check ((status = 'leased') = (lease_token is not null and lease_expires_at is not null))
);
create index notify_outbox_claim_idx on app.notify_outbox (status, created_at) where status <> 'done';
create index notify_outbox_retention_idx on app.notify_outbox (created_at);
create index notify_outbox_source_idx on app.notify_outbox (studio_id, source, at);

-- In-app notices: the record of what was said to whom (every event but the digest).
create table app.notifications (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    outbox_id  uuid null references app.notify_outbox (id) on delete set null,
    user_id    uuid not null,
    event      text not null check (event ~ '^[a-z_]+$'),
    -- Null only for the test message.
    category   text null check (category in (
                   'reviews', 'plans_dates', 'rounds', 'delivery', 'recorded_for_you',
                   'studio_notes', 'reminders', 'progress', 'feedback', 'client_answers',
                   'my_work', 'team_recorded', 'client_delays', 'clashes', 'digest',
                   'admin_alerts')),
    project_id uuid null,
    title      text not null check (char_length(title) between 1 and 500),
    body       text not null default '' check (char_length(body) <= 4000),
    -- The app path the notice opens (through /n/{id}); always app-relative.
    target     text not null default '/' check (target ~ '^/' and target !~ '^//'),
    batch_key  text null,
    created_at timestamptz not null,
    read_at    timestamptz null,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    unique (outbox_id, event, user_id)
);
create index notifications_user_idx on app.notifications (user_id, created_at desc, id desc);
create index notifications_unread_idx on app.notifications (user_id) where read_at is null;
create index notifications_retention_idx on app.notifications (created_at);

-- One message per person per channel per event (D12). `payload` holds the composed message
-- until the send reaches a final status.
create table app.notify_sends (
    id                  uuid primary key default uuidv7(),
    studio_id           uuid not null references app.studios (id),
    outbox_id           uuid null references app.notify_outbox (id) on delete set null,
    notice_id           uuid null references app.notifications (id) on delete set null,
    event               text not null check (event ~ '^[a-z_]+$'),
    user_id             uuid not null,
    channel             text not null check (channel in ('email', 'whatsapp')),
    category            text null,
    project_id          uuid null,
    -- "{outbox}:{event}:{user}:{channel}" (fallbacks and batches their own).
    idempotency_key     text not null unique check (length(idempotency_key) between 1 and 300),
    status              text not null check (status in (
                            'held', 'queued', 'sending', 'sent', 'delivered', 'failed',
                            'cancelled', 'skipped')),
    skip_reason         text null check (skip_reason in (
                            'muted', 'opted_out', 'no_consent', 'no_address', 'suppressed',
                            'channel_off', 'daily_limit', 'email_paused', 'unreachable')),
    cancel_reason       text null check (cancel_reason is null or length(cancel_reason) <= 100),
    send_after          timestamptz not null,
    batch_key           text null,
    batch_count         integer not null default 1 check (batch_count >= 1),
    batch_items         jsonb not null default '[]'::jsonb check (jsonb_typeof(batch_items) = 'array'),
    -- The WhatsApp send this email replaces (D7).
    fallback_of         uuid null references app.notify_sends (id) on delete set null,
    attempts            integer not null default 0 check (attempts >= 0),
    lease_token         uuid null,
    lease_expires_at    timestamptz null,
    provider_message_id text null,
    -- An error code, never a recipient or message text (D27).
    last_error          text null check (last_error is null or length(last_error) <= 500),
    payload             jsonb null,
    created_at          timestamptz not null default now(),
    updated_at          timestamptz not null default now(),
    sent_at             timestamptz null,
    delivered_at        timestamptz null,
    final_at            timestamptz null,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade,
    check ((status = 'sending') = (lease_token is not null and lease_expires_at is not null)),
    check ((status = 'skipped') = (skip_reason is not null)),
    check ((status = 'cancelled') = (cancel_reason is not null)),
    check (status not in ('sent', 'delivered', 'failed', 'cancelled', 'skipped') or payload is null)
);
create index notify_sends_due_idx on app.notify_sends (send_after) where status in ('held', 'queued');
create index notify_sends_lease_idx on app.notify_sends (lease_expires_at) where status = 'sending';
create index notify_sends_batch_idx on app.notify_sends (batch_key) where batch_key is not null and status in ('held', 'queued');
create index notify_sends_provider_idx on app.notify_sends (provider_message_id) where provider_message_id is not null;
create index notify_sends_user_idx on app.notify_sends (user_id, created_at);
create index notify_sends_fallback_idx on app.notify_sends (fallback_of) where fallback_of is not null;
create index notify_sends_retention_idx on app.notify_sends (studio_id, channel, created_at);

-- Per person: time zone (D9), WhatsApp state (D6, D16), email suppression (D15).
create table app.notify_profiles (
    user_id                    uuid primary key,
    studio_id                  uuid not null references app.studios (id),
    time_zone                  text null check (time_zone is null or length(time_zone) between 1 and 64),
    time_zone_source           text null check (time_zone_source in ('browser', 'manual')),
    whatsapp_opted_out_at      timestamptz null,
    whatsapp_opt_out_source    text null check (whatsapp_opt_out_source in ('portal', 'whatsapp_reply', 'admin')),
    whatsapp_informed_at       timestamptz null,
    -- Meta error 131026: skip WhatsApp for 30 days or until the number changes.
    whatsapp_unreachable_at    timestamptz null,
    whatsapp_unreachable_phone text null,
    email_suppressed_at        timestamptz null,
    email_suppressed_reason    text null check (email_suppressed_reason in ('bounce', 'complaint')),
    -- The address that bounced: a new address is not suppressed.
    email_suppressed_address   public.citext null,
    updated_at                 timestamptz not null default now(),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade,
    check ((time_zone is null) = (time_zone_source is null)),
    check ((whatsapp_opted_out_at is null) = (whatsapp_opt_out_source is null)),
    check ((email_suppressed_at is null) = (email_suppressed_reason is null))
);

-- Mutes (D5). No row = on.
create table app.notify_prefs (
    user_id    uuid not null,
    studio_id  uuid not null references app.studios (id),
    category   text not null check (category in (
                   'reviews', 'plans_dates', 'rounds', 'delivery', 'recorded_for_you',
                   'studio_notes', 'reminders', 'progress', 'feedback', 'client_answers',
                   'my_work', 'team_recorded', 'client_delays', 'clashes', 'digest',
                   'admin_alerts')),
    channel    text not null check (channel in ('email', 'whatsapp')),
    enabled    boolean not null,
    updated_at timestamptz not null default now(),
    primary key (user_id, category, channel),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);

-- Every WhatsApp consent change, for the life of the account (D6). Append-only.
create table app.whatsapp_consent (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    user_id    uuid not null,
    event      text not null check (event in ('informed', 'opted_out', 'opted_in', 'stop_received')),
    source     text not null check (source in ('portal', 'whatsapp_reply', 'admin')),
    at         timestamptz not null,
    created_at timestamptz not null default now(),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index whatsapp_consent_user_idx on app.whatsapp_consent (user_id, at);
create trigger whatsapp_consent_append_only before update or delete on app.whatsapp_consent
    for each row execute function app.guard_append_only();

-- Studio-wide channel state: notification email paused by the rate guard (D15).
create table app.notify_channel_state (
    studio_id     uuid not null references app.studios (id),
    channel       text not null check (channel in ('email', 'whatsapp')),
    paused_at     timestamptz null,
    paused_reason text null check (paused_reason is null or length(paused_reason) <= 200),
    resumed_at    timestamptz null,
    resumed_by    uuid null,
    updated_at    timestamptz not null default now(),
    primary key (studio_id, channel)
);

-- Provider webhook events (SES via SNS, Meta), kept 30 days.
create table app.notify_provider_events (
    id         bigserial primary key,
    studio_id  uuid not null references app.studios (id),
    provider   text not null check (provider in ('ses', 'meta')),
    message_id text null,
    kind       text not null check (kind ~ '^[a-z_]+$'),
    code       text null check (code is null or length(code) <= 100),
    -- No addresses or message text except an inbound reply's (forwarded, then deleted with it).
    data       jsonb not null default '{}'::jsonb,
    at         timestamptz not null,
    created_at timestamptz not null default now()
);
create index notify_provider_events_retention_idx on app.notify_provider_events (created_at);
create index notify_provider_events_message_idx on app.notify_provider_events (provider, message_id);

-- Live hints (D22): ids only, never content. Read only through app.live_read.
create table app.live_events (
    id         bigserial primary key,
    txid       xid8 not null default pg_current_xact_id(),
    studio_id  uuid not null,
    project_id uuid null,
    audience   text not null check (audience in ('studio', 'client', 'both', 'user')),
    user_id    uuid null,
    topic      text not null check (topic in (
                   'project', 'planning', 'schedule', 'versions', 'comments', 'review',
                   'history', 'work', 'notices', 'access')),
    subject_id uuid null,
    created_at timestamptz not null default now(),
    check ((audience = 'user') = (user_id is not null)),
    constraint live_events_hint_key unique nulls not distinct
        (txid, project_id, audience, user_id, topic, subject_id)
);
create index live_events_retention_idx on app.live_events (created_at);

-- Hints below this transaction id were pruned: a cursor before it gets `reset`.
create table app.live_state (
    id           integer primary key check (id = 1),
    pruned_below xid8 not null
);
insert into app.live_state (id, pruned_below) values (1, '0'::xid8);

------------------------------------------------------------------------------------------
-- 4. Producer triggers (D1)
------------------------------------------------------------------------------------------

-- The audit actions the catalogue announces (= domain::notify::catalogue::AUDIT_ACTIONS).
create function app.notify_audit_actions() returns text[]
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
        'milestone.status',
        'milestone.updated',
        'plan.confirmed',
        'plan.sent',
        'round.not_counted',
        'round.sent',
        'studio_note.posted',
        'task.updated',
        'version.approved',
        'version.shared'
    ]::text[]
$$;

-- Copies a catalogue audit row. Interprets nothing beyond reading two optional ids.
create function app.notify_from_audit() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.notify_outbox
        (studio_id, source, source_id, action, project_id, actor_id, on_behalf_id,
         subject_type, subject_id, data, at)
    values (
        new.studio_id, 'audit', new.id::text, new.action,
        coalesce(app.notify_try_uuid(new.data ->> 'project'),
                 case when new.target_type = 'project' then new.target_id end),
        new.actor_user_id,
        app.notify_try_uuid(new.data -> 'on_behalf' ->> 'id'),
        new.target_type, new.target_id, new.data, new.at);
    perform pg_notify('xp_notify', '');
    return null;
end
$$;

create trigger audit_events_notify after insert on app.audit_events
    for each row when (new.action = any (app.notify_audit_actions()))
    execute function app.notify_from_audit();

-- Copies every history row (all kinds announce something to someone, or nothing; the
-- fan-out decides).
create function app.notify_from_history() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.notify_outbox
        (studio_id, source, source_id, action, project_id, actor_id, actor_side, on_behalf_id,
         subject_type, subject_id, data, at)
    values (
        new.studio_id, 'history', new.id::text, new.kind, new.project_id, new.actor_id,
        new.actor_side, new.on_behalf_id, 'history', new.subject_id, new.facts, new.at);
    perform pg_notify('xp_notify', '');
    return null;
end
$$;

create trigger project_history_notify after insert on app.project_history
    for each row execute function app.notify_from_history();

------------------------------------------------------------------------------------------
-- 5. Live hint triggers (D22)
------------------------------------------------------------------------------------------

-- Who may see a comment: a client draft only the client side, a logged comment and a studio
-- comment only the studio, everything else both.
create function app.live_comment_audience(p_side text, p_status text) returns text
language sql immutable
as $$
    select case
        when p_side = 'client' and p_status = 'pending' then 'client'
        when p_status = 'logged' then 'studio'
        when p_side = 'studio' then 'studio'
        else 'both'
    end
$$;

-- A version is the client's to see once shared or released.
create function app.live_version_audience(p_version uuid) returns text
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(
        (select case when v.visibility = 'shared' or v.released_at is not null
                     then 'both' else 'studio' end
         from app.versions v where v.id = p_version),
        'studio')
$$;

-- A file follows its versions (any shared or released one makes it both); briefs are both.
create function app.live_file_audience(p_file uuid) returns text
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when exists (select 1 from app.files f where f.id = p_file and f.purpose = 'brief')
            then 'both'
        when exists (select 1 from app.version_items vi
                     join app.versions v on v.id = vi.version_id
                     where vi.file_id = p_file
                       and (v.visibility = 'shared' or v.released_at is not null))
            then 'both'
        else 'studio'
    end
$$;

-- The hint rows of a table over the transition rows `{r}`: (studio_id, project_id,
-- audience, user_id, topic, subject_id), one per row; live_capture collapses them.
create function app.live_query(p_table text) returns text
language sql immutable
as $$
    select case p_table
        when 'comments' then
            'select studio_id, project_id, app.live_comment_audience(side, status), null::uuid, ''comments'', version_id from {r}'
        when 'conflict_flags' then
            'select r.studio_id, r.project_id, case when r.side = ''studio'' then ''studio''
                    when exists (select 1 from app.comments c
                                 where c.id in (r.comment_a, r.comment_b) and c.status = ''pending'')
                    then ''client'' else ''both'' end,
                    null::uuid, ''comments'', r.milestone_id from {r} r'
        when 'comment_addresses' then
            'select r.studio_id, r.project_id,
                    coalesce((select app.live_comment_audience(c.side, c.status)
                              from app.comments c where c.id = r.comment_id), ''studio''),
                    null::uuid, ''comments'', r.version_id from {r} r'
        when 'comment_snapshots' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}'
        when 'comment_assignments' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}
             union all
             select studio_id, project_id, ''user'', assignee_id, ''work'', null::uuid from {r}'
        when 'versions' then
            'select studio_id, project_id,
                    case when visibility = ''shared'' or released_at is not null then ''both'' else ''studio'' end,
                    null::uuid, ''versions'', id from {r}'
        when 'version_items' then
            'select studio_id, project_id, app.live_version_audience(version_id), null::uuid, ''versions'', version_id from {r}'
        when 'files' then
            'select studio_id, project_id, app.live_file_audience(id), null::uuid, ''versions'', null::uuid from {r}'
        when 'renditions' then
            'select studio_id, project_id, app.live_file_audience(file_id), null::uuid, ''versions'', null::uuid from {r}'
        when 'milestones' then
            'select studio_id, project_id, case when kind = ''internal'' then ''studio'' else ''both'' end,
                    null::uuid, ''planning'', id from {r}'
        when 'tasks' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}
             union all
             select studio_id, project_id, ''user'', assignee_user_id, ''work'', null::uuid from {r}
             where assignee_user_id is not null'
        when 'milestone_assignees' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}
             union all
             select studio_id, project_id, ''user'', user_id, ''work'', null::uuid from {r}'
        when 'client_delay_flags' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}'
        when 'rounds' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', version_id from {r}'
        when 'approvals' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', version_id from {r}'
        when 'approval_requests' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', null::uuid from {r}'
        when 'plan_snapshots' then
            'select studio_id, project_id, ''both'', null::uuid, ''planning'', null::uuid from {r}'
        when 'date_change_requests' then
            'select studio_id, project_id, ''both'', null::uuid, ''planning'', milestone_id from {r}'
        when 'project_history' then
            'select studio_id, project_id, ''both'', null::uuid, ''history'', id from {r}'
        when 'studio_notes' then
            'select studio_id, project_id, ''both'', null::uuid, ''project'', null::uuid from {r}'
        when 'projects' then
            'select studio_id, id, ''both'', null::uuid, ''project'', null::uuid from {r}'
        when 'notifications' then
            'select studio_id, project_id, ''user'', user_id, ''notices'', null::uuid from {r}'
        when 'project_members' then
            'select studio_id, project_id, ''user'', user_id, ''access'', null::uuid from {r}'
        when 'studio_memberships' then
            'select studio_id, null::uuid, ''user'', user_id, ''access'', null::uuid from {r}'
        when 'users' then
            'select studio_id, null::uuid, ''user'', id, ''access'', null::uuid from {r}'
        when 'roles' then
            'select m.studio_id, null::uuid, ''user'', m.user_id, ''access'', null::uuid
             from {r} r join app.studio_memberships m on m.role_id = r.id
             union all
             select pm.studio_id, pm.project_id, ''user'', pm.user_id, ''access'', null::uuid
             from {r} r join app.project_members pm on pm.role_id = r.id and pm.status = ''active'''
        when 'role_capabilities' then
            'select m.studio_id, null::uuid, ''user'', m.user_id, ''access'', null::uuid
             from {r} r join app.studio_memberships m on m.role_id = r.role_id
             union all
             select pm.studio_id, pm.project_id, ''user'', pm.user_id, ''access'', null::uuid
             from {r} r join app.project_members pm on pm.role_id = r.role_id and pm.status = ''active'''
        end
$$;

-- The one hint trigger function. An insert emits for the new rows, a delete for the old ones,
-- an update for both (every audience that could see the row before or after: a hint carries
-- ids only, so telling an audience that saw the old row is safe, and unsharing must reach
-- the client). The rows of a statement collapse to one hint per (project, topic, subject):
-- `both` when both sides are concerned, else the one side. Users: status changes only
-- (sign-ins touch users constantly).
create function app.live_capture() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_rows text;
begin
    if tg_table_name = 'users' and tg_op = 'UPDATE' then
        insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id)
        select n.studio_id, null, 'user', n.id, 'access', null
        from new_rows n join old_rows o on o.id = n.id
        where n.status is distinct from o.status
        on conflict do nothing;
    else
        v_rows := replace(app.live_query(tg_table_name), '{r}',
            case tg_op when 'INSERT' then 'new_rows'
                       when 'DELETE' then 'old_rows'
                       else '(select * from new_rows union all select * from old_rows)' end);
        execute
            'insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id) '
            || 'select studio_id, project_id, '
            || '  case when bool_or(audience = ''user'') then ''user'' '
            || '       when bool_or(audience = ''both'') '
            || '         or (bool_or(audience = ''studio'') and bool_or(audience = ''client'')) then ''both'' '
            || '       else min(audience) end, '
            || '  user_id, topic, subject_id '
            || 'from (' || v_rows || ') h (studio_id, project_id, audience, user_id, topic, subject_id) '
            || 'where audience <> ''user'' or user_id is not null '
            || 'group by studio_id, project_id, user_id, topic, subject_id, audience = ''user'' '
            || 'on conflict do nothing';
    end if;
    perform pg_notify('xp_live', '');
    return null;
end
$$;

do $$
declare
    t text;
begin
    foreach t in array array[
        'comments', 'conflict_flags', 'comment_addresses', 'comment_snapshots',
        'comment_assignments', 'versions', 'version_items', 'files', 'renditions', 'milestones',
        'tasks', 'milestone_assignees', 'client_delay_flags', 'rounds', 'approvals',
        'approval_requests', 'plan_snapshots', 'date_change_requests', 'project_history',
        'studio_notes', 'projects', 'notifications', 'project_members', 'studio_memberships',
        'roles', 'role_capabilities']
    loop
        execute format(
            'create trigger %I after insert on app.%I referencing new table as new_rows
             for each statement execute function app.live_capture()', t || '_live_ins', t);
        execute format(
            'create trigger %I after update on app.%I referencing old table as old_rows new table as new_rows
             for each statement execute function app.live_capture()', t || '_live_upd', t);
        execute format(
            'create trigger %I after delete on app.%I referencing old table as old_rows
             for each statement execute function app.live_capture()', t || '_live_del', t);
    end loop;
end
$$;

-- Users: status changes and deletions only (an invited user has no stream yet).
create trigger users_live_upd after update on app.users
    referencing old table as old_rows new table as new_rows
    for each statement execute function app.live_capture();
create trigger users_live_del after delete on app.users
    referencing old table as old_rows
    for each statement execute function app.live_capture();

------------------------------------------------------------------------------------------
-- 6. The horizon reader (D23)
------------------------------------------------------------------------------------------

-- Hints with p_from <= txid < horizon, ordered by (txid, id), as a JSON array, where horizon
-- = the xmin of the current snapshot: every transaction below it has finished, so the set
-- below it can never grow later and no hint is ever skipped whatever the commit order. The
-- returned horizon is the next `p_from`. At most about p_limit hints: the batch stops before
-- the transaction that would pass the limit (one transaction larger than the limit is
-- returned whole). `too_old` when hints from p_from on were pruned (the reader resets).
create function app.live_read(p_from xid8, p_limit integer)
returns table (horizon xid8, too_old boolean, events jsonb)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_horizon xid8 := pg_snapshot_xmin(pg_current_snapshot());
    v_pruned  xid8;
    v_cut     xid8;
    v_events  jsonb;
begin
    select s.pruned_below into v_pruned from app.live_state s where s.id = 1;
    if p_from < coalesce(v_pruned, '0'::xid8) then
        return query select v_horizon, true, '[]'::jsonb;
        return;
    end if;
    select e.txid into v_cut
    from app.live_events e
    where e.txid >= p_from and e.txid < v_horizon
    order by e.txid, e.id
    offset greatest(p_limit, 1) limit 1;
    if v_cut is not null then
        if exists (select 1 from app.live_events e where e.txid >= p_from and e.txid < v_cut) then
            v_horizon := v_cut;
        else
            v_horizon := ((v_cut::text)::numeric + 1)::text::xid8;
        end if;
    end if;
    select coalesce(jsonb_agg(jsonb_build_object(
               'id', e.id, 'txid', e.txid::text, 'project', e.project_id,
               'audience', e.audience, 'user', e.user_id, 'topic', e.topic,
               'subject', e.subject_id) order by e.txid, e.id), '[]'::jsonb)
    into v_events
    from app.live_events e
    where e.txid >= p_from and e.txid < v_horizon;
    return query select v_horizon, false, v_events;
end
$$;

-- Maintenance (notifier): delete hints created before p_before and move the watermark past
-- them. Returns the number deleted.
create function app.live_prune(p_before timestamptz) returns integer
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_max xid8;
    v_n   integer;
begin
    with gone as (
        delete from app.live_events where created_at < p_before returning txid
    )
    select max(txid), count(*) into v_max, v_n from gone;
    if v_max is not null then
        update app.live_state
        set pruned_below = greatest(pruned_below, ((v_max::text)::numeric + 1)::text::xid8)
        where id = 1;
    end if;
    return v_n;
end
$$;

------------------------------------------------------------------------------------------
-- 7. Admin alerts (Plan 8 contract)
------------------------------------------------------------------------------------------

-- The alert kinds (= notify::alerts::AlertKind). Plan 8 appends by replacing this function.
create function app.notify_alert_kinds() returns text[]
language sql immutable
as $$
    select array[
        'site_down', 'disk_full', 'backup_failed', 'many_decisions_recorded',
        'email_paused', 'whatsapp_limit_near', 'delivery_failing'
    ]::text[]
$$;

-- Raise an admin alert: one outbox row (source 'alert'), unless an alert with the same
-- dedupe key was raised in the 6 hours before p_now (then false). p_studio may be null when
-- exactly one studio exists.
create function app.notify_raise_alert(
    p_studio uuid, p_kind text, p_dedupe_key text, p_title text, p_detail text, p_now timestamptz)
returns boolean
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := coalesce(p_studio, app.auth_single_studio_id());
begin
    if not (p_kind = any (app.notify_alert_kinds())) then
        raise exception 'unknown alert kind %', p_kind using errcode = '22023';
    end if;
    if p_dedupe_key is null or length(p_dedupe_key) not between 1 and 200
       or p_title is null or length(btrim(p_title)) not between 1 and 200
       or length(coalesce(p_detail, '')) > 1000 or p_now is null then
        raise exception 'invalid alert' using errcode = '22023';
    end if;
    -- Serialise raisers of one key, so two at once cannot both pass the check.
    perform pg_advisory_xact_lock(hashtextextended('notify_alert:' || p_dedupe_key, 0));
    if exists (
        select 1 from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'alert'
          and o.data ->> 'dedupe_key' = p_dedupe_key
          and o.at > p_now - interval '6 hours' and o.at <= p_now
    ) then
        return false;
    end if;
    insert into app.notify_outbox (studio_id, source, action, data, at)
    values (v_studio, 'alert', p_kind,
            jsonb_build_object('kind', p_kind, 'dedupe_key', p_dedupe_key,
                               'title', p_title, 'detail', coalesce(p_detail, '')),
            p_now);
    perform pg_notify('xp_notify', '');
    return true;
end
$$;

------------------------------------------------------------------------------------------
-- 8. Definer functions for writes without a signed-in user, and narrow xp_app helpers
------------------------------------------------------------------------------------------

-- One-click unsubscribe (the API verified the token): mute one category on one channel.
-- false when the user is unknown or inactive, the category or channel unknown, admin alerts
-- (they cannot be muted), or recorded_for_you whose other channel is already off.
create function app.notify_unsubscribe(p_user uuid, p_category text, p_channel text)
returns boolean
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_other  text := case p_channel when 'email' then 'whatsapp' else 'email' end;
begin
    if p_channel not in ('email', 'whatsapp') or p_category not in (
        'reviews', 'plans_dates', 'rounds', 'delivery', 'recorded_for_you', 'studio_notes',
        'reminders', 'progress', 'feedback', 'client_answers', 'my_work', 'team_recorded',
        'client_delays', 'clashes', 'digest', 'admin_alerts') then
        return false;
    end if;
    select u.studio_id into v_studio from app.users u where u.id = p_user and u.status = 'active';
    if v_studio is null then
        return false;
    end if;
    if p_category = 'admin_alerts' then
        return false;
    end if;
    if p_category = 'recorded_for_you' and exists (
        select 1 from app.notify_prefs p
        where p.user_id = p_user and p.category = p_category and p.channel = v_other
          and not p.enabled) then
        return false;
    end if;
    insert into app.notify_prefs (user_id, studio_id, category, channel, enabled, updated_at)
    values (p_user, v_studio, p_category, p_channel, false, now())
    on conflict (user_id, category, channel) do update set enabled = false, updated_at = now();
    return true;
end
$$;

-- A provider webhook event (the API verified the signature). Records the event and applies
-- it to the send with that provider message id:
--   delivered / delivery / read → delivered; failed → failed with p_code (Meta 131026 also
--   marks the number unreachable); bounce with p_code 'permanent' → failed 'bounce';
--   complaint, sent, transient bounces: recorded only;
--   inbound (Meta text that is not a STOP word): an outbox row 'whatsapp.inbound' with
--   p_data {from, text} and the matched users, deduped by message id; the notifier forwards it.
-- Returns whether a send matched (inbound: whether a row was queued).
create function app.notify_apply_provider_event(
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
    insert into app.notify_provider_events (studio_id, provider, message_id, kind, code, data, at)
    values (v_studio, p_provider, p_message_id, p_kind, left(p_code, 100),
            case when p_kind = 'inbound' then coalesce(p_data, '{}'::jsonb) else '{}'::jsonb end,
            p_at);

    if p_kind = 'inbound' then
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

-- SES permanent bounce or complaint: suppress the address for every user who has it, and skip
-- their email sends that have not gone yet. Returns the number of users.
create function app.notify_set_suppressed(p_email public.citext, p_reason text, p_at timestamptz)
returns integer
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_n integer;
begin
    if p_reason not in ('bounce', 'complaint') or p_email is null or p_at is null then
        raise exception 'invalid suppression' using errcode = '22023';
    end if;
    insert into app.notify_profiles
        (user_id, studio_id, email_suppressed_at, email_suppressed_reason, email_suppressed_address)
    select u.id, u.studio_id, p_at, p_reason, u.email
    from app.users u where u.email OPERATOR(public.=) p_email
    on conflict (user_id) do update
        set email_suppressed_at = excluded.email_suppressed_at,
            email_suppressed_reason = excluded.email_suppressed_reason,
            email_suppressed_address = excluded.email_suppressed_address,
            updated_at = now();
    get diagnostics v_n = row_count;
    update app.notify_sends s
    set status = 'skipped', skip_reason = 'suppressed', payload = null, final_at = p_at,
        lease_token = null, lease_expires_at = null, updated_at = now()
    from app.users u
    where u.email OPERATOR(public.=) p_email and s.user_id = u.id
      and s.channel = 'email' and s.status in ('held', 'queued');
    return v_n;
end
$$;

-- WhatsApp events for a phone number: 'stop' (a STOP reply: opt out, consent row, skip pending
-- WhatsApp sends) or 'unreachable' (Meta 131026). Returns the number of users.
create function app.notify_whatsapp_event(p_phone text, p_event text, p_at timestamptz)
returns integer
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_n integer := 0;
    r   record;
begin
    if p_event not in ('stop', 'unreachable') or p_phone is null or p_at is null then
        raise exception 'invalid whatsapp event' using errcode = '22023';
    end if;
    for r in select u.id, u.studio_id, u.phone from app.users u where u.phone = p_phone loop
        v_n := v_n + 1;
        if p_event = 'stop' then
            insert into app.notify_profiles
                (user_id, studio_id, whatsapp_opted_out_at, whatsapp_opt_out_source)
            values (r.id, r.studio_id, p_at, 'whatsapp_reply')
            on conflict (user_id) do update
                set whatsapp_opted_out_at = coalesce(app.notify_profiles.whatsapp_opted_out_at, excluded.whatsapp_opted_out_at),
                    whatsapp_opt_out_source = coalesce(app.notify_profiles.whatsapp_opt_out_source, excluded.whatsapp_opt_out_source),
                    updated_at = now();
            insert into app.whatsapp_consent (studio_id, user_id, event, source, at)
            values (r.studio_id, r.id, 'stop_received', 'whatsapp_reply', p_at);
            update app.notify_sends
            set status = 'skipped', skip_reason = 'opted_out', payload = null, final_at = p_at,
                updated_at = now()
            where user_id = r.id and channel = 'whatsapp' and status in ('held', 'queued');
        else
            insert into app.notify_profiles
                (user_id, studio_id, whatsapp_unreachable_at, whatsapp_unreachable_phone)
            values (r.id, r.studio_id, p_at, r.phone)
            on conflict (user_id) do update
                set whatsapp_unreachable_at = excluded.whatsapp_unreachable_at,
                    whatsapp_unreachable_phone = excluded.whatsapp_unreachable_phone,
                    updated_at = now();
        end if;
    end loop;
    return v_n;
end
$$;

-- Where a notice leads, for /n/{id}: the target path, its project and whether the caller is
-- the recipient. Any notice of the caller's studio (the API then checks the caller may open
-- the project; another person's notice is never marked read). No title or body.
create function app.notify_notice_target(p_id uuid)
returns table (target text, project_id uuid, mine boolean)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select n.target, n.project_id, n.user_id = app.current_user_id()
    from app.notifications n
    where n.id = p_id and n.studio_id = app.current_studio_id()
$$;

-- "Send me a test message": an outbox row for the context user, at most 3 per hour.
create function app.notify_enqueue_test(p_now timestamptz) returns boolean
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_user   uuid := app.current_user_id();
    v_studio uuid := app.current_studio_id();
begin
    if v_user is null or v_studio is null or p_now is null then
        return false;
    end if;
    perform pg_advisory_xact_lock(hashtextextended('notify_test:' || v_user::text, 0));
    if (select count(*) from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'test' and o.data ->> 'user' = v_user::text
          and o.at > p_now - interval '1 hour' and o.at <= p_now) >= 3 then
        return false;
    end if;
    insert into app.notify_outbox (studio_id, source, action, data, at)
    values (v_studio, 'test', 'test', jsonb_build_object('user', v_user), p_now);
    perform pg_notify('xp_notify', '');
    return true;
end
$$;

------------------------------------------------------------------------------------------
-- 9. Row-level security
------------------------------------------------------------------------------------------

alter table app.notify_outbox          enable row level security;
alter table app.notifications          enable row level security;
alter table app.notify_sends           enable row level security;
alter table app.notify_profiles        enable row level security;
alter table app.notify_prefs           enable row level security;
alter table app.whatsapp_consent       enable row level security;
alter table app.notify_channel_state   enable row level security;
alter table app.notify_provider_events enable row level security;
alter table app.live_events            enable row level security;
alter table app.live_state             enable row level security;
alter table app.notify_outbox          force row level security;
alter table app.notifications          force row level security;
alter table app.notify_sends           force row level security;
alter table app.notify_profiles        force row level security;
alter table app.notify_prefs           force row level security;
alter table app.whatsapp_consent       force row level security;
alter table app.notify_channel_state   force row level security;
alter table app.notify_provider_events force row level security;
alter table app.live_events            force row level security;
alter table app.live_state             force row level security;

create policy owner_all on app.notify_outbox          as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.notifications          as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.notify_sends           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.notify_profiles        as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.notify_prefs           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.whatsapp_consent       as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.notify_channel_state   as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.notify_provider_events as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.live_events            as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.live_state             as permissive for all to xp_migrator using (true) with check (true);

-- Whether the context user is an active studio user (admin pages; capabilities in code).
create function app.notify_context_is_studio() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.users u
        where u.id = app.current_user_id() and u.side = 'studio' and u.status = 'active')
$$;

-- xp_app: own notices (read, and mark read).
create policy app_own on app.notifications as permissive for select to xp_app
    using (user_id = (select app.current_user_id()));
create policy app_own_update on app.notifications as permissive for update to xp_app
    using (user_id = (select app.current_user_id()))
    with check (user_id = (select app.current_user_id()));

-- xp_app: own preferences.
create policy app_own on app.notify_prefs as permissive for all to xp_app
    using (user_id = (select app.current_user_id()))
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));

-- xp_app: own profile; studio people read the studio's (the people page shows who cannot be
-- reached; capabilities are checked in code).
create policy app_read on app.notify_profiles as permissive for select to xp_app
    using (user_id = (select app.current_user_id())
           or (studio_id = (select app.current_studio_id()) and (select app.notify_context_is_studio())));
create policy app_own_insert on app.notify_profiles as permissive for insert to xp_app
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
create policy app_own_update on app.notify_profiles as permissive for update to xp_app
    using (user_id = (select app.current_user_id()))
    with check (user_id = (select app.current_user_id()));

-- xp_app: own consent history; the portal appends with source 'portal' only.
create policy app_own on app.whatsapp_consent as permissive for select to xp_app
    using (user_id = (select app.current_user_id()));
create policy app_own_insert on app.whatsapp_consent as permissive for insert to xp_app
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id())
                and source = 'portal');

-- xp_app: studio people read and resume the studio's channel state (settings.manage in code).
create policy app_studio on app.notify_channel_state as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.notify_context_is_studio()))
    with check (studio_id = (select app.current_studio_id()) and (select app.notify_context_is_studio()));

-- xp_app: studio people read send metadata of the studio (the admin page; never `payload`,
-- see the column grant below).
create policy app_studio_read on app.notify_sends as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.notify_context_is_studio()));

-- notify_outbox, notify_provider_events, live_events, live_state: no xp_app policy (definer
-- functions only).

-- xp_notifier: the notification tables in full.
create policy notifier_all on app.notify_outbox          as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.notifications          as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.notify_sends           as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.notify_profiles        as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.notify_prefs           as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.whatsapp_consent       as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.notify_channel_state   as permissive for all to xp_notifier using (true) with check (true);
create policy notifier_all on app.notify_provider_events as permissive for all to xp_notifier using (true) with check (true);

-- xp_notifier: reads for recipients and wording (D29). Comments: never a client draft or a
-- logged comment before it is recorded.
do $$
declare
    t text;
begin
    foreach t in array array[
        'studios', 'users', 'client_users', 'client_companies', 'studio_memberships',
        'project_members', 'roles', 'role_capabilities', 'projects', 'milestones', 'tasks',
        'milestone_assignees', 'slots', 'versions', 'files', 'version_items', 'rounds',
        'comment_assignments', 'approvals', 'approval_requests', 'plan_snapshots',
        'date_change_requests', 'client_delay_flags', 'studio_notes', 'on_behalf_records',
        'project_history', 'working_calendar', 'holidays', 'audit_events']
    loop
        execute format(
            'create policy notifier_select on app.%I as permissive for select to xp_notifier using (true)', t);
        execute format('grant select on app.%I to xp_notifier', t);
    end loop;
end
$$;
create policy notifier_select on app.comments as permissive for select to xp_notifier
    using (side = 'studio' or status not in ('pending', 'logged'));
grant select on app.comments to xp_notifier;

------------------------------------------------------------------------------------------
-- 10. Grants
------------------------------------------------------------------------------------------

-- xp_app
grant select on app.notifications to xp_app;
grant update (read_at) on app.notifications to xp_app;
grant select, insert, update, delete on app.notify_prefs to xp_app;
grant select on app.notify_profiles to xp_app;
grant insert (user_id, studio_id, time_zone, time_zone_source, whatsapp_opted_out_at,
              whatsapp_opt_out_source, whatsapp_informed_at, updated_at)
    on app.notify_profiles to xp_app;
grant update (time_zone, time_zone_source, whatsapp_opted_out_at, whatsapp_opt_out_source,
              whatsapp_informed_at, updated_at)
    on app.notify_profiles to xp_app;
grant select, insert on app.whatsapp_consent to xp_app;
grant select, insert on app.notify_channel_state to xp_app;
grant update (paused_at, paused_reason, resumed_at, resumed_by, updated_at)
    on app.notify_channel_state to xp_app;
grant select (id, studio_id, outbox_id, notice_id, event, user_id, channel, category, project_id,
              status, skip_reason, cancel_reason, send_after, batch_key, batch_count, fallback_of,
              attempts, last_error, created_at, updated_at, sent_at, delivered_at, final_at)
    on app.notify_sends to xp_app;

-- xp_notifier: notification tables only (live hints through app.live_prune).
grant select, insert, update, delete on app.notify_outbox to xp_notifier;
grant select, insert, update, delete on app.notifications to xp_notifier;
grant select, insert, update, delete on app.notify_sends to xp_notifier;
grant select, insert, update, delete on app.notify_profiles to xp_notifier;
grant select, insert, update, delete on app.notify_prefs to xp_notifier;
grant select, insert on app.whatsapp_consent to xp_notifier;
grant select, insert, update, delete on app.notify_channel_state to xp_notifier;
grant select, insert, update, delete on app.notify_provider_events to xp_notifier;
grant usage on sequence app.notify_provider_events_id_seq to xp_notifier;

-- Functions: nothing for PUBLIC. Trigger functions and their helpers go to every role that
-- writes the tables they guard (the 0017 convention); live_prune to the notifier only.
revoke execute on function app.notify_try_uuid(text) from public;
revoke execute on function app.notify_audit_actions() from public;
revoke execute on function app.notify_from_audit() from public;
revoke execute on function app.notify_from_history() from public;
revoke execute on function app.live_comment_audience(text, text) from public;
revoke execute on function app.live_query(text) from public;
revoke execute on function app.live_capture() from public;
revoke execute on function app.notify_alert_kinds() from public;
revoke execute on function app.live_read(xid8, integer) from public;
revoke execute on function app.live_prune(timestamptz) from public;
revoke execute on function app.notify_raise_alert(uuid, text, text, text, text, timestamptz) from public;
revoke execute on function app.notify_unsubscribe(uuid, text, text) from public;
revoke execute on function app.notify_apply_provider_event(text, text, text, text, timestamptz, jsonb) from public;
revoke execute on function app.notify_set_suppressed(public.citext, text, timestamptz) from public;
revoke execute on function app.notify_whatsapp_event(text, text, timestamptz) from public;
revoke execute on function app.notify_notice_target(uuid) from public;
revoke execute on function app.notify_enqueue_test(timestamptz) from public;
revoke execute on function app.live_version_audience(uuid) from public;
revoke execute on function app.live_file_audience(uuid) from public;
revoke execute on function app.notify_context_is_studio() from public;

grant execute on function app.live_read(xid8, integer) to xp_app;
grant execute on function app.live_prune(timestamptz) to xp_notifier;
grant execute on function app.notify_raise_alert(uuid, text, text, text, text, timestamptz)
    to xp_app, xp_worker, xp_notifier;
grant execute on function app.notify_alert_kinds() to xp_app, xp_worker, xp_notifier;
grant execute on function app.notify_unsubscribe(uuid, text, text) to xp_app;
grant execute on function app.notify_apply_provider_event(text, text, text, text, timestamptz, jsonb) to xp_app;
grant execute on function app.notify_set_suppressed(public.citext, text, timestamptz) to xp_app;
grant execute on function app.notify_whatsapp_event(text, text, timestamptz) to xp_app;
grant execute on function app.notify_notice_target(uuid) to xp_app;
grant execute on function app.notify_enqueue_test(timestamptz) to xp_app;
grant execute on function app.notify_context_is_studio() to xp_app;
grant execute on function app.notify_try_uuid(text) to xp_app, xp_worker, xp_notifier;
grant execute on function app.notify_audit_actions() to xp_app, xp_worker, xp_notifier;
grant execute on function app.notify_from_audit() to xp_app, xp_worker, xp_notifier;
grant execute on function app.notify_from_history() to xp_app, xp_worker, xp_notifier;
grant execute on function app.live_comment_audience(text, text) to xp_app, xp_worker, xp_notifier;
grant execute on function app.live_query(text) to xp_app, xp_worker, xp_notifier;
grant execute on function app.live_capture() to xp_app, xp_worker, xp_notifier;
grant execute on function app.live_version_audience(uuid) to xp_app, xp_worker, xp_notifier;
grant execute on function app.live_file_audience(uuid) to xp_app, xp_worker, xp_notifier;

------------------------------------------------------------------------------------------
-- 11. Capabilities (D28)
------------------------------------------------------------------------------------------

-- notify.digest for the built-in Lead and Admin, alerts.receive for Admin only, in existing
-- studios (re-seeding never tops up Lead). Custom roles are not touched.
insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'notify.digest'
from app.roles r
where r.is_builtin and r.builtin_key in ('admin', 'lead')
on conflict (role_id, cap_key) do nothing;

insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'alerts.receive'
from app.roles r
where r.is_builtin and r.builtin_key = 'admin'
on conflict (role_id, cap_key) do nothing;
