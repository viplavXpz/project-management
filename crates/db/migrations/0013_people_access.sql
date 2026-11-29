-- People, access and invitations (review fixes, tasks 14-19).
--
-- 1. An Admin can delete a never-accepted invitee (a user who never signed in and never
--    accepted an invitation), for example an address a client lead invited by mistake that now
--    blocks a studio invitation (review S-8). Through a narrow definer function: xp_app has no
--    DELETE on users or invitations.
-- 2. A studio user may change a client person's project role (review P-7): the pending
--    invitation carries the role that acceptance applies, so its role_id becomes updatable.
-- 3. Deactivated people keep no assignments (review F-11): existing leftovers are cleared.

------------------------------------------------------------------------------------------
-- 1. Delete a never-accepted invitee
------------------------------------------------------------------------------------------

-- Deletes `p_user` when they are an invitee of the context user's studio who never got in:
-- status 'invited', no sign-in (last_active_at null), no accepted invitation. Their
-- invitations, memberships and assignments go with them. Only a studio context may call it
-- (the capability check, users.manage, is the application's). Returns whether it deleted.
create function app.admin_delete_invitee(p_user uuid) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if v_studio is null or app.current_side() is distinct from 'studio' then
        return false;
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
revoke all on function app.admin_delete_invitee(uuid) from public;
grant execute on function app.admin_delete_invitee(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 2. The role of a pending client invitation
------------------------------------------------------------------------------------------

grant update (role_id) on app.invitations to xp_app;

------------------------------------------------------------------------------------------
-- 3. No assignments for deactivated people
------------------------------------------------------------------------------------------

delete from app.milestone_assignees a
using app.users u
where u.id = a.user_id and u.status = 'deactivated';

update app.tasks t set assignee_user_id = null
from app.users u
where u.id = t.assignee_user_id and u.status = 'deactivated';
