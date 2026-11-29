-- Gate review of the review fixes (backend and security findings).
--
-- 1. Delivery records (O3-11, B3-7): an attempt is recorded only on a delivery that is still
--    queued (a final `sent`/`failed` row never changes again), and under a user context both
--    functions stay inside that user's studio.
-- 2. The role of a pending client invitation (S3-4): xp_app no longer updates
--    invitations.role_id directly (a client context could retarget an invitation it can see);
--    the studio changes it through a narrow definer function.
-- 3. Project access when a milestone goes (S3-1/B3-1/P3-2): the people assigned to a milestone
--    (whole-milestone or by task) and releasing those left without any assignment. Through
--    definer functions because an approved removal runs in the client's context, which can
--    read neither assignments nor studio memberships.
-- 4. Change requests remember their milestone (P3-1/B3-4): `milestone_ref` keeps the id after
--    an approved removal sets `milestone_id` to null, so the client's view of a plan being
--    changed can leave out what the client approved removing.

------------------------------------------------------------------------------------------
-- 1. Delivery records
------------------------------------------------------------------------------------------

create or replace function app.delivery_start(
    p_studio uuid, p_purpose text, p_channel text, p_invitation uuid
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio  uuid := p_studio;
    v_context uuid := app.current_studio_id();
    v_id      uuid;
begin
    if p_invitation is not null then
        select i.studio_id into v_studio from app.invitations i where i.id = p_invitation;
        if v_studio is null then
            raise exception 'unknown invitation' using errcode = 'P0002';
        end if;
    end if;
    -- A signed-in caller records deliveries of their own studio only.
    if v_context is not null and v_studio is distinct from v_context then
        raise exception 'unknown studio' using errcode = 'P0002';
    end if;
    insert into app.message_deliveries (studio_id, purpose, channel, invitation_id)
    values (v_studio, p_purpose, p_channel, p_invitation)
    returning id into v_id;
    return v_id;
end
$$;

-- Record one attempt: `queued` (failed, will retry), `sent` or `failed` (final). A delivery
-- that is already final is left as it is.
create or replace function app.delivery_attempt(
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
    where d.id = p_id
      and d.status = 'queued'
      and (app.current_studio_id() is null or d.studio_id = app.current_studio_id());
$$;

------------------------------------------------------------------------------------------
-- 2. The role of a pending client invitation
------------------------------------------------------------------------------------------

revoke update (role_id) on app.invitations from xp_app;

-- Give the live invitation of `p_user` to `p_project` the client role `p_role`. Studio
-- contexts only, for projects they can see and client roles of their studio; returns how many
-- invitations changed (0 or 1).
create function app.set_pending_invitation_role(p_project uuid, p_user uuid, p_role uuid)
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
revoke all on function app.set_pending_invitation_role(uuid, uuid, uuid) from public;
grant execute on function app.set_pending_invitation_role(uuid, uuid, uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 3. Project access when a milestone goes
------------------------------------------------------------------------------------------

-- Who is assigned to `p_milestone`, as a whole-milestone assignee or on one of its tasks. For a
-- studio context, or a client context inside the change window (approving a removal), on a
-- project the caller can see; nothing otherwise.
create function app.milestone_people(p_milestone uuid) returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select a.user_id
    from app.milestone_assignees a
    join app.milestones m on m.id = a.milestone_id
    where a.milestone_id = p_milestone
      and m.project_id in (select app.visible_project_ids())
      and (app.current_side() = 'studio' or app.change_window_open())
    union
    select t.assignee_user_id
    from app.tasks t
    join app.milestones m on m.id = t.milestone_id
    where t.milestone_id = p_milestone and t.assignee_user_id is not null
      and m.project_id in (select app.visible_project_ids())
      and (app.current_side() = 'studio' or app.change_window_open())
$$;

-- The auto-removal rule (review P-4) for `p_users` on `p_project`: a studio membership of
-- someone with no milestone and no task assignment left there ends. Same callers as above.
-- Returns the people whose membership ended (the caller audits them).
create function app.release_unassigned(p_project uuid, p_users uuid[]) returns setof uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    update app.project_members pm set status = 'removed'
    where pm.project_id = p_project and pm.user_id = any(p_users)
      and pm.role_id is null and pm.status = 'active'
      and p_project in (select app.visible_project_ids())
      and (app.current_side() = 'studio' or app.change_window_open())
      and not exists (select 1 from app.milestone_assignees a
                      where a.project_id = p_project and a.user_id = pm.user_id)
      and not exists (select 1 from app.tasks t
                      where t.project_id = p_project and t.assignee_user_id = pm.user_id)
    returning pm.user_id
$$;

revoke all on function app.milestone_people(uuid) from public;
revoke all on function app.release_unassigned(uuid, uuid[]) from public;
grant execute on function app.milestone_people(uuid) to xp_app;
grant execute on function app.release_unassigned(uuid, uuid[]) to xp_app;

------------------------------------------------------------------------------------------
-- 4. Change requests remember their milestone
------------------------------------------------------------------------------------------

alter table app.date_change_requests add column milestone_ref uuid;
update app.date_change_requests set milestone_ref = milestone_id where milestone_id is not null;

-- Requests inserted without a name take the milestone's current name; every request keeps the
-- milestone's id in `milestone_ref`.
create or replace function app.fill_change_request_name() returns trigger
language plpgsql
as $$
begin
    if new.milestone_name is null then
        select m.name into new.milestone_name from app.milestones m where m.id = new.milestone_id;
    end if;
    new.milestone_ref := coalesce(new.milestone_ref, new.milestone_id);
    return new;
end
$$;
