-- What the client reads about delays in their project history, and is emailed from it (owner
-- decision, 18 Dec 2026; docs/superpowers/specs/2026-12-18-rounds-and-delays-design.md):
--
--   dates_shifted    the studio moved the open dates after a late answer or a pause (subject:
--                    the `date_shifts` row);
--   project_paused   the project is on hold (subject: the `project_pauses` row);
--   project_resumed  it was picked up again (subject: the same row).
--
-- All three are the studio's, never recorded on the client's behalf. A history row is copied to
-- the notify outbox by 0028's trigger, which is how the client is emailed.
--
-- Expand-only: the kind check gets three more kinds (every row valid before stays valid), and the
-- insert policy accepts them when their subject is real.

alter table app.project_history drop constraint project_history_kind_check;
alter table app.project_history add constraint project_history_kind_check
    check (kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined',
                    'finals_released', 'finals_withdrawn',
                    'feedback_sent', 'items_approved', 'version_approved',
                    'extra_round_requested', 'extra_round_decided', 'review_reopened',
                    'changes_checked',
                    'dates_shifted', 'project_paused', 'project_resumed'));

-- Whether a delay row of the studio's names a real subject of the project.
create function app.delay_history_matches(p_kind text, p_project uuid, p_subject uuid)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when p_kind = 'dates_shifted' then exists (
            select 1 from app.date_shifts s
            where s.id = p_subject and s.project_id = p_project
              and s.studio_id = app.current_studio_id() and s.outcome = 'moved')
        when p_kind = 'project_paused' then exists (
            select 1 from app.project_pauses p
            where p.id = p_subject and p.project_id = p_project
              and p.studio_id = app.current_studio_id())
        when p_kind = 'project_resumed' then exists (
            select 1 from app.project_pauses p
            where p.id = p_subject and p.project_id = p_project
              and p.studio_id = app.current_studio_id() and p.resumed_at is not null)
        else false
    end
$$;
revoke all on function app.delay_history_matches(text, uuid, uuid) from public;
grant execute on function app.delay_history_matches(text, uuid, uuid) to xp_app;

-- 0023's policy, with the delay kinds on the studio's side.
drop policy app_insert on app.project_history;
create policy app_insert on app.project_history as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and actor_id = (select app.current_user_id())
        and (
            (
                (select app.current_side()) = 'studio'
                and actor_side = 'studio'
                and (kind in ('finals_released', 'finals_withdrawn')
                     or (kind in ('dates_shifted', 'project_paused', 'project_resumed')
                         and on_behalf_id is null
                         and (select app.delay_history_matches(kind, project_id, subject_id)))
                     or (select app.history_matches_decision(kind, project_id, subject_id,
                                                             on_behalf_id, actor_id)))
            )
            or (
                (select app.current_side()) = 'client'
                and actor_side = 'client'
                and on_behalf_id is null
                and (
                    ((select app.change_window_open())
                     and kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined'))
                    or ((select app.review_window_open())
                        and kind in ('feedback_sent', 'items_approved', 'version_approved',
                                     'extra_round_requested', 'changes_checked'))
                )
                and (select app.history_matches_decision(kind, project_id, subject_id, null,
                                                         actor_id))
            )
        )
    );
