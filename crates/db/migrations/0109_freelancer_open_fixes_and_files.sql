-- A freelancer works on a milestone through a fix only while it is open (review of the lead page,
-- minor 5, 17 Dec 2026).
--
-- 0100 says a freelancer works on a milestone when she "holds an open comment on one of its
-- versions (a fix someone gave her)", but counted any comment ever given her: once given a fix,
-- now resolved, she could upload there for good. Open is what 0048 counts as work still on a
-- person (`app.guest_has_review_work`): open, in progress, reopened or addressed, not deleted.
--
-- The function is 0100's but for that filter. Its grants stay (create or replace keeps them).
-- New: app.current_user_works_on_file, the same rule for re-processing and deleting a file, and
-- a restrictive UPDATE policy on versions (0100 covered inserting them only).

create or replace function app.current_user_works_on_milestone(p_milestone uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.milestone_assignees a
                   where a.milestone_id = p_milestone and a.user_id = app.current_user_id())
        or exists (select 1 from app.tasks t
                   where t.milestone_id = p_milestone and t.assignee_user_id = app.current_user_id())
        or exists (select 1 from app.comment_assignments ca
                   join app.comments c on c.id = ca.comment_id
                   where c.milestone_id = p_milestone and ca.assignee_id = app.current_user_id()
                     and c.deleted_at is null
                     and c.status in ('open', 'in_progress', 'reopened', 'addressed'))
$$;

-- The same rule for a file a freelancer re-processes or deletes: she works on every milestone the
-- file is known on (the versions holding it, deleted ones too, and the version its upload was
-- for). True for a file known on none. Security definer: the caller may not read every version
-- (a deleted one) or another person's upload session. Runs for the caller only.
create function app.current_user_works_on_file(p_file uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select not exists (
        select 1
        from (select v.milestone_id
              from app.version_items vi
              join app.versions v on v.id = vi.version_id
              where vi.file_id = p_file
              union
              select v.milestone_id
              from app.upload_sessions s
              join app.versions v on v.id = s.version_id
              where s.file_id = p_file) m
        where not app.current_user_works_on_milestone(m.milestone_id))
$$;
revoke all on function app.current_user_works_on_file(uuid) from public;
grant execute on function app.current_user_works_on_file(uuid) to xp_app;

-- A version's own changes (its label, its note, its deletion) follow the same rule: 0100 limited
-- inserting versions and writing their items, not updating them. The API asks first
-- (`routes::versions::writable`); a freelancer never shares, releases or sets watermarks (her
-- role has no such capability), so no other path is narrowed. Restrictive, as 0100's.
create policy freelancer_own_jobs_update on app.versions as restrictive for update to xp_app
    using (not (select app.current_user_is_freelancer())
           or (select app.current_user_works_on_milestone(milestone_id)))
    with check (not (select app.current_user_is_freelancer())
                or (select app.current_user_works_on_milestone(milestone_id)));
