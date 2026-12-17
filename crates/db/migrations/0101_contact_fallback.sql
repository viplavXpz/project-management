-- UX review 15 Dec: item 11.1 (clients always see a studio person) and owner decision D7
-- (approve with notes, at the end).
--
-- Until now a project with no client contact (or one who can no longer be it) showed the client
-- no studio person at all: "ask your contact at the studio" led nowhere, and client emails were
-- unsigned. Now the person the client sees is, in order:
--   1. the project's named contact (`projects.contact_user_id`), while eligible and on the project
--      (the rule of 0026/0027, unchanged);
--   2. else whoever started the project (`projects.created_by`, 0085: staff artists run their own
--      projects), while an active, non-freelancer studio user who may post studio notes on it and
--      still reaches it;
--   3. else an Admin of the studio (eligible as in 1; Admins first, then by name).
-- The named contact itself is unchanged: the studio still chooses it, and the picker still lists
-- the same people. Only what is read (by the client, and by the notifier for the Reply-To, the
-- signature and the first recipient of a client's reply) falls back.

-- Internal: the person the client sees for `p_project`, or null. Only definer functions call it.
create function app.contact_person_raw(p_project uuid) returns uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(
        (select p.contact_user_id
         from app.projects p
         where p.id = p_project
           and p.contact_user_id is not null
           and app.contact_eligible_raw(p.contact_user_id, p.studio_id)
           and app.contact_reaches_raw(p.contact_user_id, p.id)),
        (select u.id
         from app.projects p
         join app.users u on u.id = p.created_by and u.studio_id = p.studio_id
         join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
         join app.role_capabilities rc on rc.role_id = m.role_id and rc.studio_id = m.studio_id
         where p.id = p_project
           and u.side = 'studio'
           and u.status = 'active'
           and not m.is_freelancer
           and rc.cap_key = 'studio_note.post'
           and app.contact_reaches_raw(u.id, p.id)
         limit 1),
        (select u.id
         from app.projects p
         join app.users u on u.studio_id = p.studio_id
         join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
         join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
         where p.id = p_project
           and app.contact_eligible_raw(u.id, p.studio_id)
         order by (r.is_builtin and r.builtin_key = 'admin') desc, u.display_name, u.id
         limit 1)
    )
$$;
revoke all on function app.contact_person_raw(uuid) from public;

-- The client's read (0027): the same columns, now with the fallback.
create or replace function app.project_contact(p_project uuid) returns table (display_name text, email text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.display_name, u.email::text
    from app.users u
    where u.id = app.contact_person_raw(p_project)
      and p_project in (select app.visible_project_ids())
$$;
revoke all on function app.project_contact(uuid) from public;
grant execute on function app.project_contact(uuid) to xp_app;

-- The same person with their id, for projects the caller can see: what decides whether a client
-- may read who recorded a decision (`db::contact::recording_contacts`). The id never leaves the
-- API.
create function app.project_contact_ids(p_projects uuid[])
returns table (project_id uuid, user_id uuid, display_name text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id, u.id, u.display_name
    from unnest(p_projects) as p (id)
    join app.users u on u.id = app.contact_person_raw(p.id)
    where p.id in (select app.visible_project_ids())
$$;
revoke all on function app.project_contact_ids(uuid[]) from public;
grant execute on function app.project_contact_ids(uuid[]) to xp_app;

-- The notifier's read (0029): the same person, plus the name to sign client emails with.
create or replace function app.notify_project_contact(p_project uuid)
returns table (user_id uuid, email text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.email::text
    from app.users u
    where u.id = app.contact_person_raw(p_project)
$$;
revoke all on function app.notify_project_contact(uuid) from public;
grant execute on function app.notify_project_contact(uuid) to xp_notifier;

create function app.notify_project_signer(p_project uuid)
returns table (display_name text, email text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.display_name, u.email::text
    from app.users u
    where u.id = app.contact_person_raw(p_project)
$$;
revoke all on function app.notify_project_signer(uuid) from public;
grant execute on function app.notify_project_signer(uuid) to xp_notifier;

------------------------------------------------------------------------------------------
-- D7 (owner decision, 16 Dec 2026): "Approve with these notes (no new round)". The client's
-- unsent comments go to the studio with the approval in a round that is not counted, written
-- at insert (the update policy stays studio-only). The API is the only path that sets these,
-- always together (`db::rounds::approve_with_notes`); the table's checks keep them consistent.
------------------------------------------------------------------------------------------
grant insert (not_counted_reason, not_counted_by, not_counted_at) on app.rounds to xp_app;
