-- Round 2 of the 23 Dec 2026 audit, studio permissions (area 3), with round 3's studio fixes (area
-- 4), round 4's (area 7), round 5's (area 6) and round 6's (area 6). Expand-only: three functions
-- are redefined with the same signatures; one trigger function and its trigger, five functions and
-- one restrictive policy are added. The release before this one keeps working on it, except that
-- an artist who is not the project's Lead can no longer take a colleague off it (6.1).
--
--  1. 3.1: only a Lead changes the client contact. Being the contact makes a person the project's
--     Lead (0142, D1), so the contact is changed only by someone who holds `version.share` on the
--     project (its creator, its contact, an Admin or a Lead Artist), by whoever manages people (a
--     person made a freelancer hands their projects over), by the migrator, or with no person
--     (system work). The API checks the same in `routes::contact`.
--  2. B3 (owner, 24 Dec 2026): a guest (on a project only to QC a draft, or for work passed on to
--     them) never shares, not even a draft they made: `app.artist_may_share`.
--  3. 3.5: `app.not_for_artists` counts as an artist every member who is not a guest and lacks the
--     project's narrowed `version.share` (0142): not a role reaching every project, not the creator,
--     not the contact. Before, everyone whose role held `version.share` (every built-in Artist) was
--     left out, so on "artists share" projects every colleague's draft went to the Lead's Home.
--     Round 3 (4.1): such an artist takes the row from the Lead only for a draft they made or
--     uploaded to (`app.version_makers`). A draft only freelancers made stays on the Lead's Home;
--     the project's artists may still share it from the review room.
--  4. Round 3 (4.4, audit D15): `app.client_time_zones` reads the stored time zone, and nothing else,
--     of client people on the projects the caller sees. A client's own row rule hides a colleague's
--     profile, so the days worked out from an approver's zone differed by who read them.
--  5. Round 4 (7.1, 7.2): who stays when their last assignment goes is decided inside the
--     definer, so a client approving a milestone's removal no longer takes the project's creator
--     or contact off it, and turns someone with open review work into a guest instead of removing
--     them: `app.release_or_keep_unassigned`. A share someone asked for no longer keeps them
--     (`app.keeps_as_guest`). Round 5 (6.3): whoever it removes also loses the comments still
--     given to them (closed ones: open ones keep them), as taking someone off by hand does, and
--     each is audited as `comment.unassigned`.
--  6. Round 6 (6.1, owner B16): only the project's Lead takes a colleague off it, also when the
--     colleague's last task or milestone assignment is reassigned or deleted:
--     `app.current_user_leads_project` (whoever manages people, a role reaching every project, or
--     the project's creator or contact on it as a full member) gates
--     `app.release_or_keep_unassigned`, and a restrictive policy holds a direct write of a
--     studio membership to `removed` to the same test (or to the person themselves). An artist
--     assigned to a colleague's project, who may assign its tasks, reassigns the work but the
--     colleague stays on the project. The API decides the same in
--     `db::project_people::release_if_unassigned`.
--
-- Every statement may run again (`create or replace`, `drop policy if exists`; the two-argument
-- `app.release_or_keep_unassigned` of an earlier draft of this file is dropped if it exists).
-- Redefined from their latest definitions (0050, 0048): `app.artist_may_share`,
-- `app.not_for_artists`, `app.release_unassigned`.
-- Added: `app.version_makers`, `app.client_time_zones`, `app.keeps_as_guest`,
-- `app.current_user_leads_project`, `app.release_or_keep_unassigned`; the policy
-- `studio_member_removed_by_lead` on `app.project_members`.

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. Only a Lead changes the contact
------------------------------------------------------------------------------------------

-- Runs as the caller (not a definer), so `current_user` is the role that writes.
create or replace function app.projects_contact_lead_guard() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if new.contact_user_id is distinct from old.contact_user_id
       and current_user <> 'xp_migrator'
       and app.current_user_id() is not null
       and not app.current_user_has_project_cap(old.id, 'version.share')
       and not app.current_user_has_studio_cap('users.manage') then
        raise exception 'only the project''s Lead changes its client contact' using errcode = '42501';
    end if;
    return new;
end
$$;
revoke all on function app.projects_contact_lead_guard() from public;
grant execute on function app.projects_contact_lead_guard() to xp_app;
create or replace trigger projects_contact_lead_guard before update of contact_user_id on app.projects
    for each row execute function app.projects_contact_lead_guard();

------------------------------------------------------------------------------------------
-- 2. A guest never shares (B3)
------------------------------------------------------------------------------------------

-- Who made `p_version`: whoever created it and whoever uploaded one of its files (a file carried
-- over from an earlier version is not one). Runs as the caller.
create or replace function app.version_makers(p_version uuid) returns uuid[]
language sql stable
set search_path = app, pg_temp
as $$
    select array_agg(x.maker)
    from (select v.created_by as maker from app.versions v where v.id = p_version
          union
          select f.uploaded_by from app.version_items vi join app.files f on f.id = vi.file_id
          where vi.version_id = p_version and vi.carried_from_version_id is null) x
$$;
revoke all on function app.version_makers(uuid) from public;
grant execute on function app.version_makers(uuid) to xp_app, xp_notifier;

-- Whether `p_user` may share `p_version` as an artist (D11), whatever the project's setting: an
-- active full-time person on the project, not as a guest, whose role uploads versions, for a review
-- version that was not taken back from the client, that they made (`app.version_makers`), or that
-- only freelancers made and uploaded to: nobody of them may. Whether somebody is a freelancer is
-- read as it is now, not as it was when the work was made. Runs as the caller: the Lead's home
-- asks it for other people.
create or replace function app.artist_may_share(p_version uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.versions v
        join app.users u on u.id = p_user and u.studio_id = v.studio_id
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.role_capabilities rc on rc.role_id = m.role_id and rc.cap_key = 'version.upload'
        join app.project_members pm on pm.project_id = v.project_id and pm.user_id = u.id
         and pm.role_id is null and pm.status = 'active'
         -- B3: a guest holds a freelancer's rights, and a freelancer does not share.
         and not pm.guest
        cross join lateral (select app.version_makers(v.id) as ids) makers
        where v.id = p_version and v.kind = 'review' and v.deleted_at is null
          -- Not one that was taken back. (While the client has it, sharing is `already_shared`.)
          and not (v.ever_shared and v.visibility = 'internal')
          and u.side = 'studio' and u.status = 'active' and not m.is_freelancer
          and (p_user = any(makers.ids)
               or not exists (select 1 from unnest(makers.ids) as maker(id)
                              where not exists (select 1 from app.studio_memberships fm
                                                where fm.user_id = maker.id
                                                  and fm.is_freelancer))))
$$;

------------------------------------------------------------------------------------------
-- 3. Who is an artist for the Lead's Home
------------------------------------------------------------------------------------------

-- Of `p_versions`, those no artist of theirs shares: the Lead's home has a row for them also where
-- the artists share. An artist here is a member, not a guest, without the project's
-- `version.share` (`app.current_user_has_project_cap`): a role reaching every project holds it
-- everywhere, the others only on the projects they created or are the contact of. Round 3 (4.1):
-- only an artist who made the draft or uploaded to it counts; a draft only freelancers made is
-- the Lead's row, though any artist may share it. Runs as the caller.
create or replace function app.not_for_artists(p_versions uuid[]) returns setof uuid
language sql stable
set search_path = app, pg_temp
as $$
    select v.id from app.versions v
    where v.id = any(p_versions)
      and not exists (
          select 1 from app.project_members pm
          join app.projects p on p.id = pm.project_id
          join app.studio_memberships m on m.user_id = pm.user_id and m.studio_id = pm.studio_id
          join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
          where pm.project_id = v.project_id and pm.role_id is null and pm.status = 'active'
            and not pm.guest
            and not (exists (select 1 from app.role_capabilities rc
                             where rc.role_id = m.role_id and rc.cap_key = 'version.share')
                     -- `is not distinct from`: a project with no creator or no contact.
                     and (r.project_scope = 'all'
                          or p.created_by is not distinct from pm.user_id
                          or p.contact_user_id is not distinct from pm.user_id))
            and pm.user_id = any(app.version_makers(v.id))
            and app.artist_may_share(v.id, pm.user_id))
$$;

------------------------------------------------------------------------------------------
-- 4. Client time zones, the same for every reader (D15)
------------------------------------------------------------------------------------------

-- Of `p_users`, the stored time zone of each client person on a project the caller sees (any
-- membership, a past one too: an approver may have left since), or of anyone for the notifier.
-- Only the zone: no address, no channel, no consent. A client's row rule on `notify_profiles`
-- shows them their own profile alone, so without this a colleague's approval was dated by IST for
-- them and by the approver's own day for the studio.
create or replace function app.client_time_zones(p_users uuid[])
returns table (user_id uuid, time_zone text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select n.user_id, n.time_zone
    from app.notify_profiles n
    join app.users u on u.id = n.user_id and u.studio_id = n.studio_id and u.side = 'client'
    where n.user_id = any(p_users)
      and (app.session_is_notifier()
           or (n.studio_id = app.current_studio_id()
               and exists (select 1 from app.project_members pm
                           where pm.user_id = n.user_id
                             and pm.project_id in (select app.visible_project_ids()))))
$$;
revoke all on function app.client_time_zones(uuid[]) from public;
grant execute on function app.client_time_zones(uuid[]) to xp_app, xp_notifier;

------------------------------------------------------------------------------------------
-- 5. Who stays when their last assignment goes (round 4, 7.1 and 7.2; round 6, 6.1)
------------------------------------------------------------------------------------------

-- Round 6 (6.1, owner B16): whether the caller leads `p_project`, so may take a colleague off it:
-- whoever manages people (`users.manage`), a role reaching every project (Admin, Lead Artist), or
-- the project's creator or contact on it as a full member (not a guest). The same test as
-- `db::project_people::caller_leads`, which asks this function. Only for a studio caller, about a
-- project of their studio. Security definer: the caller may not read every membership. Runs for
-- the caller only.
create or replace function app.current_user_leads_project(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(app.current_side() = 'studio', false)
       and exists (select 1 from app.projects p
                   where p.id = p_project and p.studio_id = app.current_studio_id())
       and (app.current_user_has_studio_cap('users.manage')
            or exists (select 1 from app.studio_memberships m
                       join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
                       where m.user_id = app.current_user_id()
                         and m.studio_id = app.current_studio_id()
                         and r.project_scope = 'all')
            or exists (select 1 from app.project_members pm
                       join app.projects p on p.id = pm.project_id
                       where pm.project_id = p_project and pm.user_id = app.current_user_id()
                         and pm.role_id is null and pm.status = 'active' and not pm.guest
                         and pm.user_id in (p.created_by, p.contact_user_id)))
$$;
revoke all on function app.current_user_leads_project(uuid) from public;
grant execute on function app.current_user_leads_project(uuid) to xp_app;

-- Round 6 (6.1): a studio membership is ended (`removed`) only by the project's Lead
-- (`app.current_user_leads_project`), by the person themselves, or by the definers above and
-- below (they run as the owner). An artist on a colleague's project may assign its tasks
-- (`app.may_write_project_member`), so without this a direct write could take the colleague off
-- with their last task. Client memberships (`role_id` set) are left to `client.invite`
-- (`app.may_write_project_member`). Only the row as written is tested: reactivating someone, or
-- making a guest a full member, is not a removal.
drop policy if exists studio_member_removed_by_lead on app.project_members;
create policy studio_member_removed_by_lead on app.project_members as restrictive for update to xp_app
    with check (current_user = 'xp_migrator'
                or role_id is not null
                or status <> 'removed'
                or user_id = (select app.current_user_id())
                or (select app.current_user_leads_project(project_id)));

-- Whether review work still on `p_user` keeps them on `p_project` as a guest once no assignment
-- does: a comment passed on to them that is still open, or a QC check they were asked for. Not a
-- share they asked for (7.2): a guest never shares (B3), so keeping them for it only hid why
-- the share was refused at the end of its hold. `app.guest_has_review_work`, which counts the
-- share, still decides when `app.release_spent_guests` ends a guest. Runs as the caller.
--
-- The two differ on purpose (round 5, 6.5): a member made a guest for an open comment whose own
-- share still waits is kept until the share's hold ends, because `app.guest_is_spent` counts the
-- share. Only a waiting share, with nothing else, never makes anyone a guest. A test pins both
-- (`people_access::a_guest_whose_share_waits_stays_until_the_hold_ends`).
create or replace function app.keeps_as_guest(p_project uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.comment_assignments a
        join app.comments c on c.id = a.comment_id
        where a.project_id = p_project and a.assignee_id = p_user
          and c.deleted_at is null and c.status in ('open', 'in_progress', 'reopened', 'addressed'))
        or exists (
        select 1 from app.qc_requests q
        where q.project_id = p_project and q.checker_id = p_user and q.state = 'asked')
$$;
revoke all on function app.keeps_as_guest(uuid, uuid) from public;
grant execute on function app.keeps_as_guest(uuid, uuid) to xp_app;

-- 0048's `app.release_unassigned`, deciding inside the definer who stays (7.1). A client
-- approving a milestone's removal cannot see the studio's memberships (0007), so the API's own
-- filters matched nobody for them and this function then removed everyone it was given. Of
-- `p_users`, each active studio membership of `p_project` with no milestone or task assignment
-- left:
--  - the project's creator or contact (its Lead, D1) stays as they are;
--  - a member who is not a guest, whose role does not reach every project, and whom
--    `app.keeps_as_guest` keeps, becomes a guest (`kept`), with a freelancer's rights (D2),
--    until `app.release_spent_guests` ends it;
--  - anyone else whom `app.keeps_as_guest` does not keep is removed (not `kept`).
-- Each person removed loses the comments still given to them on the project (round 5, 6.3), one
-- `comment.unassigned` audit row each at `p_at`, as `db::assignments::clear_for_user` does.
-- Only for the project's Lead who may change its people (round 6, 6.1:
-- `app.current_user_leads_project`, where 0048 asked only `app.may_write_project_member`), whoever
-- records the client's decision there, or a client while a change window is open (XSEC-8). Anyone
-- else who may change its people (an artist assigned to a colleague's project) releases only
-- themselves: the colleague stays on it as they are. The caller audits both lists.
drop function if exists app.release_or_keep_unassigned(uuid, uuid[]);
create or replace function app.release_or_keep_unassigned(p_project uuid, p_users uuid[],
                                                          p_at timestamptz)
returns table (person uuid, kept boolean)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_users uuid[];
    v_kept uuid[];
    v_removed uuid[];
begin
    if not coalesce(p_project in (select app.visible_project_ids()), false) then
        return;
    end if;
    if (app.current_side() = 'studio'
        and ((app.may_write_project_member(p_project, null)
              and app.current_user_leads_project(p_project))
             or app.current_user_has_project_cap(p_project, 'client_decision.record')))
       or (app.current_side() = 'client' and app.change_window_open()) then
        v_users := p_users;
    elsif app.current_side() = 'studio' and app.may_write_project_member(p_project, null) then
        v_users := array(select u from unnest(p_users) u where u = app.current_user_id());
    else
        return;
    end if;
    with k as (
        update app.project_members pm set guest = true
        where pm.project_id = p_project and pm.user_id = any(v_users)
          and pm.role_id is null and pm.status = 'active' and not pm.guest
          and not exists (select 1 from app.projects lp
                          where lp.id = p_project and pm.user_id in (lp.created_by, lp.contact_user_id))
          and not exists (select 1 from app.studio_memberships sm
                          join app.roles r on r.id = sm.role_id
                          where sm.user_id = pm.user_id and r.project_scope = 'all')
          and not exists (select 1 from app.milestone_assignees a
                          where a.project_id = p_project and a.user_id = pm.user_id)
          and not exists (select 1 from app.tasks t
                          where t.project_id = p_project and t.assignee_user_id = pm.user_id)
          and app.keeps_as_guest(p_project, pm.user_id)
        returning pm.user_id)
    select coalesce(array_agg(k.user_id), '{}') into v_kept from k;
    with r as (
        update app.project_members pm set status = 'removed'
        where pm.project_id = p_project and pm.user_id = any(v_users)
          and pm.role_id is null and pm.status = 'active'
          and not exists (select 1 from app.projects lp
                          where lp.id = p_project and pm.user_id in (lp.created_by, lp.contact_user_id))
          and not exists (select 1 from app.milestone_assignees a
                          where a.project_id = p_project and a.user_id = pm.user_id)
          and not exists (select 1 from app.tasks t
                          where t.project_id = p_project and t.assignee_user_id = pm.user_id)
          and not app.keeps_as_guest(p_project, pm.user_id)
        returning pm.user_id)
    select coalesce(array_agg(r.user_id), '{}') into v_removed from r;
    with gone as (
        delete from app.comment_assignments a
        where a.project_id = p_project and a.assignee_id = any(v_removed)
        returning a.studio_id, a.comment_id, a.assignee_id)
    insert into app.audit_events
        (studio_id, actor_user_id, action, target_type, target_id, data, at)
    select gone.studio_id, null, 'comment.unassigned', 'comment', gone.comment_id,
           jsonb_build_object('project', p_project,
                              'before', jsonb_build_object('assignee', gone.assignee_id),
                              'after', jsonb_build_object('assignee', null),
                              'reason', 'left_project'), p_at
    from gone;
    return query
        select u, true from unnest(v_kept) u
        union all
        select u, false from unnest(v_removed) u;
end
$$;
revoke all on function app.release_or_keep_unassigned(uuid, uuid[], timestamptz) from public;
grant execute on function app.release_or_keep_unassigned(uuid, uuid[], timestamptz) to xp_app;

-- Same signature, owner and grants: the people the function above removed. The release before
-- this one calls it; the people it now keeps as guests go unaudited there until the API swap.
create or replace function app.release_unassigned(p_project uuid, p_users uuid[]) returns setof uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    select r.person from app.release_or_keep_unassigned(p_project, p_users, now()) r where not r.kept
$$;
