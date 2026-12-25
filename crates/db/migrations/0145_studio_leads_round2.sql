-- Round 2 of the 23 Dec 2026 audit, studio permissions (area 3), with round 3's studio fixes (area
-- 4). Expand-only: two functions are redefined with the same signatures; one trigger function and
-- its trigger, and two functions, are added. The release before this one keeps working on it.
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
--
-- Redefined from their latest definitions (0050): `app.artist_may_share`, `app.not_for_artists`.
-- Added: `app.version_makers`, `app.client_time_zones`.

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. Only a Lead changes the contact
------------------------------------------------------------------------------------------

-- Runs as the caller (not a definer), so `current_user` is the role that writes.
create function app.projects_contact_lead_guard() returns trigger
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
create trigger projects_contact_lead_guard before update of contact_user_id on app.projects
    for each row execute function app.projects_contact_lead_guard();

------------------------------------------------------------------------------------------
-- 2. A guest never shares (B3)
------------------------------------------------------------------------------------------

-- Who made `p_version`: whoever created it and whoever uploaded one of its files (a file carried
-- over from an earlier version is not one). Runs as the caller.
create function app.version_makers(p_version uuid) returns uuid[]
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
create function app.client_time_zones(p_users uuid[])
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
