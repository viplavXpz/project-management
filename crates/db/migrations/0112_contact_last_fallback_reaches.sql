-- The client's last fallback reaches the project too (review of the lead page, also noted,
-- 17 Dec 2026).
--
-- app.contact_person_raw (0101) is, in order: the named contact, whoever started the project,
-- else an Admin (else any eligible studio-wide person). The first two must also reach the project
-- (0027's S-3 rule); the third did not ask. With today's eligibility (studio-wide roles only)
-- every eligible person reaches every project, so nothing changes now: the check is explicit so a
-- later change to eligibility cannot show the client someone who is not on the project (0027's
-- reasoning).
--
-- The function is 0101's but for that one condition. Its grants stay (create or replace keeps
-- them: the owner's alone, asked by the contact functions only).

create or replace function app.contact_person_raw(p_project uuid) returns uuid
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
           and app.contact_reaches_raw(u.id, p.id)
         order by (r.is_builtin and r.builtin_key = 'admin') desc, u.display_name, u.id
         limit 1)
    )
$$;
