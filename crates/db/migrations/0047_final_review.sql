-- Final review S8 (decisions.md 19): an open question about the plan stays open when the plan is
-- confirmed. It closes when the studio marks it answered or a newer plan is sent.
--
-- Redefined, from its only definition (0045): app.plan_question_open(app.plan_questions). Same
-- signature, rights and search_path; "the plan is not confirmed" is no longer asked.

create or replace function app.plan_question_open(q app.plan_questions) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select q.answered_at is null and exists (
        select 1 from app.plan_snapshots s join app.projects p on p.id = s.project_id
        where s.id = q.snapshot_id and s.status in ('sent', 'withdrawn', 'confirmed')
          and p.archived_at is null
          and not exists (select 1 from app.plan_snapshots n
                          where n.project_id = s.project_id and n.version > s.version))
$$;
