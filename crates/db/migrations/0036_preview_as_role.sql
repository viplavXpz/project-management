-- FX7 (SPEC-6): "preview as role". A role preview is a preview session owned by the Admin whose
-- target is the Admin themself and which names the studio role to read the app as.

alter table app.sessions
    add column preview_role_id uuid null references app.roles (id) on delete cascade;

drop function app.auth_create_session(uuid, uuid, bytea, timestamptz, timestamptz, text, uuid);
create function app.auth_create_session(
    p_studio uuid, p_user_id uuid, p_token_hash bytea, p_now timestamptz,
    p_expires_at timestamptz, p_user_agent text, p_preview_target_id uuid,
    p_preview_role_id uuid default null
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if not exists (select 1 from app.users u
                   where u.id = p_user_id and u.studio_id = p_studio and u.status = 'active') then
        raise exception 'session owner is not an active user of the studio'
            using errcode = 'P0001';
    end if;
    insert into app.sessions (studio_id, user_id, token_hash, expires_at, last_seen_at,
                              user_agent, preview_target_id, preview_role_id)
    values (p_studio, p_user_id, p_token_hash, p_expires_at, p_now, p_user_agent,
            p_preview_target_id, p_preview_role_id)
    returning id into v_id;
    update app.users u
    set last_active_at = greatest(u.last_active_at, p_now)
    where u.id = p_user_id;
    return v_id;
end
$$;
revoke all on function app.auth_create_session(uuid, uuid, bytea, timestamptz, timestamptz, text, uuid, uuid) from public;
grant execute on function app.auth_create_session(uuid, uuid, bytea, timestamptz, timestamptz, text, uuid, uuid) to xp_app;

drop function app.auth_find_session(bytea, timestamptz);
create function app.auth_find_session(p_token_hash bytea, p_now timestamptz)
returns table (session_id uuid, studio_id uuid, user_id uuid, preview_target_id uuid,
               expires_at timestamptz, last_seen_at timestamptz, preview_role_id uuid)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select s.id, s.studio_id, s.user_id, s.preview_target_id, s.expires_at, s.last_seen_at,
           s.preview_role_id
    from app.sessions s
    where s.token_hash = p_token_hash
      and s.expires_at > p_now
$$;
revoke all on function app.auth_find_session(bytea, timestamptz) from public;
grant execute on function app.auth_find_session(bytea, timestamptz) to xp_app;
