-- Task 8: invitations.
--
-- 1. Accepting an invitation writes the `invitation.accepted` audit entry in the same
--    transaction (inside the same SECURITY DEFINER function), so both acceptance paths (one-time
--    code sign-in and Google sign-in) audit identically without the API holding a user context
--    before sign-in completes. CREATE OR REPLACE keeps the signature, owner and grants of 0002.
-- 2. At most one pending (not accepted, not revoked) invitation per invitee and scope
--    (studio-wide or one project), so concurrent invites cannot leave two live invitations.
--
-- No new RESTRICTIVE policy or guard trigger is added (ruling R18 needs no exemption); the
-- audit insert runs as the owner, which has the permissive owner policy on audit_events.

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

create unique index invitations_one_pending_per_scope
    on app.invitations (studio_id, user_id, (coalesce(project_id, '00000000-0000-0000-0000-000000000000'::uuid)))
    where accepted_at is null and revoked_at is null;
