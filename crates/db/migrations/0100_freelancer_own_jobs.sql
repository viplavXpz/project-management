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

-- ---------------------------------------------------------------------------------------------
-- UX review 15 Dec, owner decision D4: milestones follow their start dates, Final delivery last;
-- the order by hand stays as an option. New projects start in date order; projects that exist
-- keep the order they have (`manual`) until someone chooses date order: a sent plan is never
-- reordered under the client.
-- ---------------------------------------------------------------------------------------------

alter table app.projects add column milestone_order text not null default 'manual'
    check (milestone_order in ('date', 'manual'));
alter table app.projects alter column milestone_order set default 'date';
grant update (milestone_order) on app.projects to xp_app;

-- Put the milestones of `p_project` in date order: start, then end, Final delivery last. Only the
-- positions change. Security definer: it runs at the end of a transaction that already wrote the
-- project's milestones (a date, a new milestone), and moves rows that writer may not reach itself.
create function app.milestones_in_date_order(p_project uuid) returns void
language sql volatile security definer
set search_path = app, pg_temp
as $$
    with ordered as (
        select id, (row_number() over (
                    order by (kind = 'delivery'), planned_start, planned_end, position, id) - 1)::int as pos
        from app.milestones where project_id = p_project)
    update app.milestones m set position = o.pos
    from ordered o
    where m.id = o.id and m.position <> o.pos
$$;
revoke all on function app.milestones_in_date_order(uuid) from public;
grant execute on function app.milestones_in_date_order(uuid) to xp_app;

-- At the end of the transaction (after every row of a plan table or a template is written), a
-- project in date order is sorted again. Position-only updates do not fire it.
create function app.keep_date_order() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if exists (select 1 from app.projects p
               where p.id = new.project_id and p.milestone_order = 'date' and p.archived_at is null) then
        perform app.milestones_in_date_order(new.project_id);
    end if;
    return null;
end
$$;
revoke all on function app.keep_date_order() from public;

create constraint trigger milestones_date_order
    after insert or update of planned_start, planned_end, kind on app.milestones
    deferrable initially deferred
    for each row execute function app.keep_date_order();
