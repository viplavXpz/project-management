-- UX review 15 Dec, item 12.1: a freelancer's upload rights cover only her own jobs, and nothing
-- she uploads reaches the client without a staff member.
--
-- Whatever their role holds (the same rule as D12, "a freelancer does not share"):
--   * a freelancer writes versions (drafts and finals) and their items only on a milestone she
--     works on: she is one of its people, holds one of its jobs, or holds an open comment on one of
--     its versions (a fix someone gave her);
--   * a freelancer does not upload brief files: brief files show to the client at once. A staff
--     member adds them.
-- Restrictive policies, so they only narrow what the existing permissive policies allow. Staff
-- (anyone not marked as a freelancer) are not affected.

-- Whether the caller works on milestone `p_milestone`. Security definer: the caller may not read
-- every assignee row. Runs for the caller only.
create function app.current_user_works_on_milestone(p_milestone uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.milestone_assignees a
                   where a.milestone_id = p_milestone and a.user_id = app.current_user_id())
        or exists (select 1 from app.tasks t
                   where t.milestone_id = p_milestone and t.assignee_user_id = app.current_user_id())
        or exists (select 1 from app.comment_assignments ca
                   join app.comments c on c.id = ca.comment_id
                   where c.milestone_id = p_milestone and ca.assignee_id = app.current_user_id())
$$;
grant execute on function app.current_user_works_on_milestone(uuid) to xp_app;

-- The same, through a version.
create function app.current_user_works_on_version(p_version uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.versions v
                   where v.id = p_version
                     and app.current_user_works_on_milestone(v.milestone_id))
$$;
grant execute on function app.current_user_works_on_version(uuid) to xp_app;

create policy freelancer_own_jobs on app.versions as restrictive for insert to xp_app
    with check (not (select app.current_user_is_freelancer())
                or app.current_user_works_on_milestone(milestone_id));

create policy freelancer_own_jobs_insert on app.version_items as restrictive for insert to xp_app
    with check (not (select app.current_user_is_freelancer())
                or app.current_user_works_on_version(version_id));
create policy freelancer_own_jobs_update on app.version_items as restrictive for update to xp_app
    using (not (select app.current_user_is_freelancer())
           or app.current_user_works_on_version(version_id))
    with check (not (select app.current_user_is_freelancer())
                or app.current_user_works_on_version(version_id));
create policy freelancer_own_jobs_delete on app.version_items as restrictive for delete to xp_app
    using (not (select app.current_user_is_freelancer())
           or app.current_user_works_on_version(version_id));

create policy freelancer_no_brief on app.files as restrictive for insert to xp_app
    with check (purpose <> 'brief' or not (select app.current_user_is_freelancer()));
