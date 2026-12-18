-- Review rounds per step (owner decision, 18 Dec 2026; docs/superpowers/specs/
-- 2026-12-18-rounds-and-delays-design.md). A project counts its feedback rounds one of two ways:
--
--   'project'   N rounds shared across the whole project (what every project did before);
--   'milestone' N rounds on each review or delivery step, counted on that step.
--
-- Every existing project keeps 'project'. The mode is chosen on Create and may change only while
-- the project has no round at all: a round's `extra` mark and its extra-round request were decided
-- under the mode of the day, and a recount under another rule would contradict them. The API says
-- so first (`round_mode_locked`); the trigger below is the backstop.
--
-- Expand-only: one column with a default, its grants, one trigger.

alter table app.projects add column round_mode text not null default 'project'
    check (round_mode in ('project', 'milestone'));

grant insert (round_mode) on app.projects to xp_app;
grant update (round_mode) on app.projects to xp_app;

create function app.guard_round_mode() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if new.round_mode is distinct from old.round_mode
       and exists (select 1 from app.rounds r where r.project_id = new.id) then
        raise exception 'round_mode_locked' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.guard_round_mode() from public;
grant execute on function app.guard_round_mode() to xp_app;

create trigger projects_round_mode_guard before update of round_mode on app.projects
    for each row execute function app.guard_round_mode();
