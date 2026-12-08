-- Sales CRM, lane C (calling): the reps' softphones, the provider's callbacks as received, and
-- each call's own state (incoming ring order, recording copy).
--
-- Row-level security:
-- * sales_softphones: a rep reads their own row; the sales lead, a holder of
--   sales.calling_admin and the system context read every row. Only sales.calling_admin and the
--   system context write; a rep marks their own phone ready through
--   app.sales_softphone_ready().
-- * sales_call_events: the system context only (provider callbacks; no person reads them).
-- * sales_call_state: visible with its call (app.sales_calls' own policy decides).

create table app.sales_softphones (
    user_id       uuid primary key,
    studio_id     uuid not null references app.studios (id),
    -- The rep's user at the provider (their email); null until set up there.
    provider_user text null,
    -- The browser device's SIP id ("sip:<user>"), where incoming calls ring. Not a secret: the
    -- softphone's login is read from the provider per request and never stored.
    sip_id        text null,
    -- The rep's own mobile (E.164), the last step of an incoming call.
    mobile_e164   text null check (mobile_e164 is null or mobile_e164 ~ '^\+[1-9][0-9]{6,14}$'),
    enabled       boolean not null default false,
    -- The rep's phone tab registered and said so; refreshed while it stays registered.
    ready_until   timestamptz null,
    -- A plain note from the last set-up (e.g. the provider may still ring the mobile).
    warning       text null,
    updated_at    timestamptz not null,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_softphones_studio_idx on app.sales_softphones (studio_id, enabled, ready_until);

create table app.sales_call_events (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    provider         text not null,
    provider_call_id text null,
    received_at      timestamptz not null,
    body             jsonb not null
);
create index sales_call_events_call_idx on app.sales_call_events (studio_id, provider, provider_call_id);

create table app.sales_call_state (
    call_id      uuid primary key,
    studio_id    uuid not null,
    -- Incoming: the ring order fixed at the first request, the next step to offer, the last
    -- request seen (a retry of the same request replays its answer) and who is being rung.
    ring_steps   jsonb null,
    ring_attempt int not null default 0 check (ring_attempt >= 0),
    ring_marker  text null,
    rung_user_id uuid null,
    rung_at      timestamptz null,
    rung_step    jsonb null,
    -- The recording: waiting to be copied, copied (an attachment of kind recording refers to the
    -- call), never came, or deleted after the retention period.
    recording    text not null default 'none'
                 check (recording in ('none', 'waiting', 'ready', 'failed', 'purged')),
    updated_at   timestamptz not null,
    foreign key (call_id, studio_id) references app.sales_calls (id, studio_id) on delete cascade,
    foreign key (rung_user_id, studio_id) references app.users (id, studio_id)
);

-- The recording purge reads recordings by age (design §14: an index for every filter).
create index sales_attachments_recording_age_idx on app.sales_attachments (studio_id, created_at)
    where kind = 'recording';
-- A call's recording.
create index sales_attachments_recording_ref_idx on app.sales_attachments (ref_id)
    where kind = 'recording';
-- Pending wrap-ups and calls in progress of one rep.
create index sales_calls_rep_open_idx on app.sales_calls (rep_id, started_at desc)
    where wrapped_up_at is null;

alter table app.sales_softphones enable row level security;
alter table app.sales_softphones force row level security;
alter table app.sales_call_events enable row level security;
alter table app.sales_call_events force row level security;
alter table app.sales_call_state enable row level security;
alter table app.sales_call_state force row level security;

create policy owner_all on app.sales_softphones  as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_call_events as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_call_state  as permissive for all to xp_migrator using (true) with check (true);

create policy app_select on app.sales_softphones as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or (select app.sales_has_cap('sales.calling_admin'))
                or user_id in (select app.sales_visible_owner_ids())));
create policy app_write on app.sales_softphones as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_has_cap('sales.calling_admin'))
                or ((select app.current_user_id()) is null and (select app.sales_sees_all()))))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_has_cap('sales.calling_admin'))
                     or ((select app.current_user_id()) is null and (select app.sales_sees_all()))));

create policy app_system on app.sales_call_events as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and (select app.current_user_id()) is null and (select app.sales_sees_all()))
    with check (studio_id = (select app.sales_studio_id())
                and (select app.current_user_id()) is null and (select app.sales_sees_all()));

create policy app_all on app.sales_call_state as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_calls c where c.id = call_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_calls c where c.id = call_id));

grant select, insert, update, delete on app.sales_softphones to xp_app;
grant select, insert, update, delete on app.sales_call_events to xp_app;
grant select, insert, update, delete on app.sales_call_state to xp_app;

-- The signed-in rep's phone tab registered (p_until in the future) or went away (null). Only
-- their own row, only when calling is switched on for them. Definer: reps do not write the
-- softphone table otherwise. Returns whether a row changed.
create function app.sales_softphone_ready(p_until timestamptz, p_now timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or not app.sales_has_cap('sales.use') then
        return false;
    end if;
    update app.sales_softphones
       set ready_until = p_until, updated_at = p_now
     where user_id = v_user and studio_id = app.current_studio_id() and enabled;
    return found;
end
$$;
revoke all on function app.sales_softphone_ready(timestamptz, timestamptz) from public;
grant execute on function app.sales_softphone_ready(timestamptz, timestamptz) to xp_app;
