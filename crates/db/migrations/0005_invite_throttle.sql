-- Invitation throttling (ruling R21d).
--
-- * Per inviter: at most N invitation requests per window, counting every attempt, concealed
--   ones included, so the answer depends only on the inviter.
-- * Per target identifier: at most N message deliveries (invitations and resends) per window,
--   across inviters. Over the cap the caller still answers identically and just skips the send.
--
-- Like the OTP tables, the log is reachable only through SECURITY DEFINER functions (owner
-- xp_migrator, search_path pinned, EXECUTE for xp_app only, caller-supplied p_now per R8).
-- The functions are context-bound: they need app.user_id and act in that user's studio.
-- No policy for xp_app and no xp_app privileges exist on the table, so ruling R18 (restrictive
-- policies must exempt xp_migrator) does not apply; the owner policy below is the same as on
-- every other table.

create table app.invite_throttle_log (
    id         bigserial primary key,
    studio_id  uuid not null references app.studios (id),
    kind       text not null check (kind in ('request', 'delivery')),
    -- request: the inviter's user id; delivery: the normalised identifier.
    subject    text not null,
    at         timestamptz not null,
    created_at timestamptz not null default now()
);
create index invite_throttle_log_idx on app.invite_throttle_log (studio_id, kind, subject, at);

alter table app.invite_throttle_log enable row level security;
alter table app.invite_throttle_log force row level security;
create policy owner_all on app.invite_throttle_log as permissive for all to xp_migrator
    using (true) with check (true);

-- Count one invitation request by the context user at p_now. False (and nothing recorded) when
-- p_max requests already happened within p_window.
create function app.invite_reserve_request(p_now timestamptz, p_max integer, p_window interval)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user   uuid := app.current_user_id();
    v_studio uuid := app.current_studio_id();
begin
    if v_user is null or v_studio is null then
        return false;
    end if;
    perform pg_advisory_xact_lock(hashtextextended('xp_invite_request:' || v_user::text, 0));
    if (select count(*) from app.invite_throttle_log l
        where l.studio_id = v_studio and l.kind = 'request' and l.subject = v_user::text
          and l.at > p_now - p_window) >= p_max then
        return false;
    end if;
    insert into app.invite_throttle_log (studio_id, kind, subject, at)
    values (v_studio, 'request', v_user::text, p_now);
    return true;
end
$$;

-- Reserve one message to p_identifier at p_now. False (nothing recorded) when p_max messages
-- were already reserved for it within p_window.
create function app.invite_reserve_delivery(
    p_identifier text, p_now timestamptz, p_max integer, p_window interval
) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if app.current_user_id() is null or v_studio is null then
        return false;
    end if;
    perform pg_advisory_xact_lock(
        hashtextextended('xp_invite_delivery:' || v_studio::text || ':' || p_identifier, 0));
    if (select count(*) from app.invite_throttle_log l
        where l.studio_id = v_studio and l.kind = 'delivery' and l.subject = p_identifier
          and l.at > p_now - p_window) >= p_max then
        return false;
    end if;
    insert into app.invite_throttle_log (studio_id, kind, subject, at)
    values (v_studio, 'delivery', p_identifier, p_now);
    return true;
end
$$;

revoke all on function app.invite_reserve_request(timestamptz, integer, interval) from public;
revoke all on function app.invite_reserve_delivery(text, timestamptz, integer, interval) from public;
grant execute on function app.invite_reserve_request(timestamptz, integer, interval) to xp_app;
grant execute on function app.invite_reserve_delivery(text, timestamptz, integer, interval) to xp_app;
