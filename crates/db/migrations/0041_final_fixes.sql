-- Final fixes after the security re-test.
--
-- NEW-3: an invitation to a project that was archived after it was sent is no longer valid. The
-- accept function is a definer, so the 0037 trigger (which only binds the app login) does not
-- see it; the function refuses itself. The invitation stays unconsumed, like an expired one.
-- Only the project grant is affected: invitations without a project (staff accounts) are not.
-- Taken from 0004 (the latest definition) with one added check.
create or replace function app.auth_accept_invitation(p_invitation_id uuid, p_now timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v app.invitations%rowtype;
begin
    select * into v
    from app.invitations i
    where i.id = p_invitation_id
      and i.accepted_at is null
      and i.revoked_at is null
      and i.expires_at > p_now
    for update;
    if not found then
        return false;
    end if;
    if not exists (select 1 from app.users u
                   where u.id = v.user_id and u.status <> 'deactivated') then
        return false;
    end if;
    if v.project_id is not null and app.project_is_archived(v.project_id) then
        return false;
    end if;

    update app.invitations i set accepted_at = p_now where i.id = v.id;
    update app.users u set status = 'active' where u.id = v.user_id and u.status = 'invited';
    if v.project_id is not null then
        insert into app.project_members as pm (project_id, user_id, studio_id, role_id, status)
        values (v.project_id, v.user_id, v.studio_id, v.role_id, 'active')
        on conflict (project_id, user_id)
        do update set status = 'active', role_id = excluded.role_id;
    end if;

    insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id,
                                  data, at)
    values (v.studio_id, v.user_id, 'invitation.accepted', 'invitation', v.id,
            jsonb_build_object('side', v.side, 'role_id', v.role_id,
                               'project_id', v.project_id),
            p_now);
    return true;
end
$$;
