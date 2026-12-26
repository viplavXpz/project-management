-- The studio fixes of the 23 Dec 2026 audit (owner decisions D1, D2, D12, D14), with round 5's
-- (area 6: 6.1, 6.4, B16) and round 6's (area 6: 6.2, B19; 6.6). Expand-only: one function is redefined, functions are added, five
-- policies are narrowed (same names and commands), two policies are added, one nullable column.
-- The release before this one keeps working on it.
--
--  1. D2: someone on a project only as a guest (to QC one draft, or for a comment passed on to
--     them) holds no more there than a freelancer would, less brief files, which the API refuses
--     them anyway (round 6, 6.6): `app.guest_caps()`. Round 5 (6.1): the
--     freelancer's "own jobs only" and "no brief files" rules (0100, 0103, 0109) bite on such a
--     guest too: `app.current_user_limited_on(project)`. (A guest never shares: 0145, B3.)
--  2. D1 and B16 (owner, 26 Dec 2026): the Lead's powers, `app.lead_caps()`: sharing, the
--     project's settings, archiving it, sending the plan, recording the client's decisions,
--     inviting or removing client people, extra rounds and marking a round not counted; and
--     (B19, owner 27 Dec 2026) moving the client's agreed dates or asking the client for a date
--     change, the client-visible studio note, and the watermark. On a
--     project a role reaches only by being on it, they count where the person created the project
--     or is its contact. Roles that reach every project (Admin, Lead Artist) are not narrowed. So
--     "the Lead shares", "QC required" (only the Lead shares without it), take back, finals and
--     the two settings follow the project, and artists keep full control of the projects they
--     created (9 Dec 2026); an artist assigned to a colleague's project keeps drafts, comments and
--     tasks. Both in `app.current_user_has_project_cap`; the API decides the same in
--     `db::principal_loader::project_grant` (`db::roles::LEAD_CAPS`).
--  3. D14: client contacts and company details. A studio person without `people.view_client_contacts`
--     reads client people only of the projects they see (their names stay on what they wrote); one
--     without the companies right (`project.create`, or sales) reads only the companies of the
--     projects they see.
--  4. D12: `notifications.batch_items`, so the comments a client adds to an open round within 15
--     minutes are one notice per person. Its CHECK is added `not valid` and left so (round 6,
--     6.6): the column is new, so every existing row is null and passes, and new rows are
--     checked; validating it in this transaction would scan the table under the exclusive lock
--     that adding the column takes.
--
-- Every statement may run again (`create or replace`, `drop policy if exists`, `if not exists`).
-- Redefined from its latest definition (0032): `app.current_user_has_project_cap`.
-- Narrowed: the restrictive policies `freelancer_own_jobs` (0100, 0103),
-- `freelancer_own_jobs_insert`, `_update`, `_delete` (0100, 0103) and `freelancer_no_brief` (0100).

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. Guests
------------------------------------------------------------------------------------------

-- The capabilities a guest membership may use: the freelancer's list less `brief.upload`, which
-- the database (`freelancer_no_brief` below) and the API refuse a guest anyway (round 6, 6.6)
-- (`db::roles::GUEST_CAPS`; a test keeps the two the same).
create or replace function app.guest_caps() returns text[]
language sql immutable
set search_path = app, pg_temp
as $$
    select array['project.view', 'milestone.view_internal_work', 'version.view_internal',
                 'version.view_shared', 'version.upload', 'comment.create', 'comment.resolve_own',
                 'files.view_internal', 'final.download', 'final.upload',
                 'people.view_artist_names', 'work.status_own']::text[]
$$;
revoke all on function app.guest_caps() from public;
grant execute on function app.guest_caps() to xp_app;

-- Round 5 (6.1): whether the caller is held to a freelancer's limits on `p_project`: a freelancer
-- anywhere, or a guest on that project whose role does not reach every project (as
-- `app.current_user_has_project_cap` reads a guest). The API asks it in `routes::versions::own_job`
-- and `not_freelancer_brief`. Security definer: the caller may not read every membership. Runs for
-- the caller only.
create or replace function app.current_user_limited_on(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_is_freelancer()
        or exists (select 1 from app.project_members pm
                   join app.studio_memberships m on m.user_id = pm.user_id and m.studio_id = pm.studio_id
                   join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
                   where pm.project_id = p_project and pm.user_id = app.current_user_id()
                     and pm.role_id is null and pm.status = 'active' and pm.guest
                     and r.project_scope is distinct from 'all')
$$;
revoke all on function app.current_user_limited_on(uuid) from public;
grant execute on function app.current_user_limited_on(uuid) to xp_app;

-- 0100's and 0103's "own jobs only" and "no brief files", for whoever `app.current_user_limited_on`
-- the row's project. Same names, commands and roles; only the first test changes.
alter policy freelancer_own_jobs on app.versions
    with check (not (select app.current_user_limited_on(project_id))
                or (select app.current_user_works_on_milestone(milestone_id)));
alter policy freelancer_own_jobs_insert on app.version_items
    with check (not (select app.current_user_limited_on(project_id))
                or (select app.current_user_works_on_version(version_id)));
alter policy freelancer_own_jobs_update on app.version_items
    using (not (select app.current_user_limited_on(project_id))
           or (select app.current_user_works_on_version(version_id)))
    with check (not (select app.current_user_limited_on(project_id))
                or (select app.current_user_works_on_version(version_id)));
alter policy freelancer_own_jobs_delete on app.version_items
    using (not (select app.current_user_limited_on(project_id))
           or (select app.current_user_works_on_version(version_id)));
alter policy freelancer_no_brief on app.files
    with check (purpose <> 'brief' or not (select app.current_user_limited_on(project_id)));

------------------------------------------------------------------------------------------
-- 2. The project capability, with guests and the Lead's powers
------------------------------------------------------------------------------------------

-- The Lead's powers (D1, B16, B19): the capabilities an assigned-scope role holds on a project
-- only where the person created it or is its contact (`db::roles::LEAD_CAPS`; a test keeps the
-- two the same). Client-facing or hard to undo: sharing, the project's settings (round limit,
-- feedback mode, company), archiving, sending the plan, recording the client's decisions
-- (approvals, date changes), inviting or removing client people, extra rounds, marking a round
-- not counted; and (B19) moving the client's agreed dates or asking the client for a date change
-- (`date_change.request`), the client-visible studio note (`studio_note.post`) and the watermark
-- (`watermark.manage`). Taking a colleague off the project follows the same rule
-- (`db::project_people::remove_studio_member`, and when their last assignment goes,
-- `app.current_user_leads_project` in 0145).
create or replace function app.lead_caps() returns text[]
language sql immutable
set search_path = app, pg_temp
as $$
    select array['version.share', 'project.edit', 'project.archive', 'plan.send',
                 'client_decision.record', 'client.invite', 'extra_round.decide',
                 'round.mark_not_counted', 'date_change.request', 'studio_note.post',
                 'watermark.manage']::text[]
$$;
revoke all on function app.lead_caps() from public;
grant execute on function app.lead_caps() to xp_app;

create or replace function app.current_user_has_project_cap(p_project uuid, p_cap text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case app.current_side()
        when 'studio' then
            app.current_user_has_studio_cap(p_cap)
            and exists (select 1 from app.projects p
                        where p.id = p_project and p.studio_id = app.current_studio_id())
            and exists (
                select 1
                from app.studio_memberships m
                join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
                where m.user_id = app.current_user_id()
                  and (r.project_scope = 'all'
                       or exists (select 1 from app.project_members pm
                                  join app.projects p on p.id = pm.project_id
                                  where pm.project_id = p_project
                                    and pm.user_id = m.user_id
                                    and pm.status = 'active'
                                    -- D2: a guest holds a freelancer's rights here.
                                    and (not pm.guest or p_cap = any (app.guest_caps()))
                                    -- D1, B16: the Lead's powers: the project's creator or
                                    -- contact.
                                    and (not (p_cap = any (app.lead_caps()))
                                         or (not pm.guest
                                             and (p.created_by = pm.user_id
                                                  or p.contact_user_id = pm.user_id))))))
        when 'client' then exists (
            select 1
            from app.users u
            join app.project_members pm on pm.user_id = u.id and pm.studio_id = u.studio_id
            join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id
            join app.role_capabilities rc on rc.role_id = r.id and rc.cap_key = p_cap
            where u.id = app.current_user_id()
              and u.status = 'active'
              and u.side = 'client'
              and r.side = 'client'
              and pm.project_id = p_project
              and pm.status = 'active')
        else false
    end
$$;
revoke all on function app.current_user_has_project_cap(uuid, text) from public;
grant execute on function app.current_user_has_project_cap(uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3. Client contacts and company details
------------------------------------------------------------------------------------------

-- Whether the caller reads every client person's contact details: `people.view_client_contacts`,
-- whoever manages people (`users.manage`), or sales (whose leads become client contacts).
create or replace function app.current_user_sees_client_contacts() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_has_studio_cap('people.view_client_contacts')
        or app.current_user_has_studio_cap('users.manage')
        or app.sales_has_cap('sales.use')
        or app.sales_has_cap('sales.see_all')
$$;

-- Whether the caller reads every company: whoever makes projects, or sales (as the Companies list,
-- `routes::companies::lists_companies`).
create or replace function app.current_user_lists_companies() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_has_studio_cap('project.create')
        or app.sales_has_cap('sales.use')
        or app.sales_has_cap('sales.see_all')
$$;

-- The client people of the projects the caller sees, members now or before.
create or replace function app.visible_project_client_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select pm.user_id from app.project_members pm
    where pm.role_id is not null and pm.project_id in (select app.visible_project_ids())
$$;

-- The companies of the projects the caller sees.
create or replace function app.visible_project_company_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.client_company_id from app.projects p
    where p.id in (select app.visible_project_ids())
$$;

revoke all on function app.current_user_sees_client_contacts() from public;
revoke all on function app.current_user_lists_companies() from public;
revoke all on function app.visible_project_client_ids() from public;
revoke all on function app.visible_project_company_ids() from public;
grant execute on function app.current_user_sees_client_contacts() to xp_app;
grant execute on function app.current_user_lists_companies() to xp_app;
grant execute on function app.visible_project_client_ids() to xp_app;
grant execute on function app.visible_project_company_ids() to xp_app;

-- The owner passes first: the definer functions (app.current_side and the rest) read app.users
-- as xp_migrator, which these xp_app policies reach too.
drop policy if exists app_client_contacts on app.users;
create policy app_client_contacts on app.users as restrictive for select to xp_app
    using (current_user = 'xp_migrator'
           or side = 'studio'
           or (select app.current_side()) is distinct from 'studio'
           or (select app.current_user_sees_client_contacts())
           or id in (select app.visible_project_client_ids()));

drop policy if exists app_companies_right on app.companies;
create policy app_companies_right on app.companies as restrictive for select to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_side()) is distinct from 'studio'
           or (select app.current_user_lists_companies())
           or id in (select app.visible_project_company_ids()));

------------------------------------------------------------------------------------------
-- 4. One notice for the comments added to a round within 15 minutes
------------------------------------------------------------------------------------------

-- The items of a grouped notice (`{key, kind, id, item}`, as `notify_sends.batch_items`).
-- The CHECK is added `not valid` and not validated here (round 6, 6.6): the column is new, so
-- every row already there is null and passes, and every row written from now on is checked.
-- A VALIDATE in this transaction would still scan the table under the exclusive lock that
-- adding the column takes.
alter table app.notifications add column if not exists batch_items jsonb null;
alter table app.notifications drop constraint if exists notifications_batch_items_check;
alter table app.notifications add constraint notifications_batch_items_check
    check (batch_items is null or jsonb_typeof(batch_items) = 'array') not valid;
