-- Delivery records for outbound messages (review O-13).
--
-- Every sign-in code and invitation send gets one row: queued when the send starts, then each
-- attempt updates it (attempts, the provider's error code or message id) until it is `sent` or
-- finally `failed`. No recipient and no message content is stored: an invitation row points at
-- its invitation, a sign-in code row only says which channel.
--
-- Writes happen off the request path, often before sign-in (no app.user_id), so they go through
-- two SECURITY DEFINER functions (owner xp_migrator, search_path pinned, EXECUTE for xp_app
-- only). xp_app may read invitation rows of the invitations it can already see: the policy
-- defers to the invitations table's own row-level security.

create table app.message_deliveries (
    id                  uuid primary key default uuidv7(),
    studio_id           uuid not null references app.studios (id),
    purpose             text not null check (purpose in ('sign_in_code', 'invitation')),
    channel             text not null check (channel in ('email', 'whatsapp')),
    invitation_id       uuid references app.invitations (id) on delete cascade,
    status              text not null default 'queued' check (status in ('queued', 'sent', 'failed')),
    attempts            integer not null default 0 check (attempts >= 0),
    -- The provider's error code of the latest failed attempt (never message text).
    error_code          text check (error_code is null or length(error_code) <= 200),
    provider_message_id text check (provider_message_id is null or length(provider_message_id) <= 200),
    created_at          timestamptz not null default now(),
    updated_at          timestamptz not null default now(),
    check ((purpose = 'invitation') = (invitation_id is not null))
);
create index message_deliveries_invitation_idx on app.message_deliveries (invitation_id, id)
    where invitation_id is not null;

alter table app.message_deliveries enable row level security;
alter table app.message_deliveries force row level security;
create policy owner_all on app.message_deliveries as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_read_invitation on app.message_deliveries as permissive for select to xp_app
    using (
        invitation_id is not null
        and exists (select 1 from app.invitations i where i.id = invitation_id)
    );
grant select on app.message_deliveries to xp_app;

-- Start recording one send. For an invitation the studio is the invitation's own.
create function app.delivery_start(
    p_studio uuid, p_purpose text, p_channel text, p_invitation uuid
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := p_studio;
    v_id     uuid;
begin
    if p_invitation is not null then
        select i.studio_id into v_studio from app.invitations i where i.id = p_invitation;
        if v_studio is null then
            raise exception 'unknown invitation' using errcode = 'P0002';
        end if;
    end if;
    insert into app.message_deliveries (studio_id, purpose, channel, invitation_id)
    values (v_studio, p_purpose, p_channel, p_invitation)
    returning id into v_id;
    return v_id;
end
$$;

-- Record one attempt: `queued` (failed, will retry), `sent` or `failed` (final).
create function app.delivery_attempt(
    p_id uuid, p_status text, p_error_code text, p_provider_message_id text
) returns void
language sql volatile security definer
set search_path = app, pg_temp
as $$
    update app.message_deliveries d
    set attempts = d.attempts + 1,
        status = p_status,
        error_code = left(p_error_code, 200),
        provider_message_id = left(p_provider_message_id, 200),
        updated_at = now()
    where d.id = p_id;
$$;

revoke all on function app.delivery_start(uuid, text, text, uuid) from public;
revoke all on function app.delivery_attempt(uuid, text, text, text) from public;
grant execute on function app.delivery_start(uuid, text, text, uuid) to xp_app;
grant execute on function app.delivery_attempt(uuid, text, text, text) to xp_app;
