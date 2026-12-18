-- Rolling back over migration 0128: set the delay rows of the clients' project history aside.
--
-- 0128 (18 Dec 2026) lets app.project_history hold three new kinds: dates_shifted, project_paused
-- and project_resumed. The release before it stops at a kind it does not know, so after the first
-- pause or moved date every client on that project would get an error on their home page and on the
-- project page. This moves those rows, whole, into app.rollback_history_held and takes them out of
-- the history. Nothing is lost: put-back-delay-history.sql puts them back as they were.
--
-- deploy/rollback.sh runs it. By hand (deploy/backup/README.md, section 3):
--   xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - \
--       < deploy/rollback/set-aside-delay-history.sql
--
-- It works as xp_migrator: the history is append-only for everyone but that role (0021). All or
-- nothing, and safe to run again: rows written since are added to those set aside.
begin;
set local role xp_migrator;
set local lock_timeout = '10s';
set local client_min_messages = warning;

-- The columns of the history as it is, ids, times and commit order (seq) included. A project that
-- is deleted takes its rows along, as it does in the history.
create table if not exists app.rollback_history_held (
    like app.project_history,
    held_at timestamptz not null default now(),
    primary key (id),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade
);
-- The owner's alone: no policy and no right for any role the portal runs as.
alter table app.rollback_history_held enable row level security;
alter table app.rollback_history_held force row level security;
revoke all on app.rollback_history_held from public, xp_app, xp_worker, xp_notifier, xp_ops;

-- Nobody adds to the history between the copy and the delete.
lock table app.project_history in share row exclusive mode;

do $$
declare
    v_kinds constant text[] := array['dates_shifted', 'project_paused', 'project_resumed'];
    v_left bigint;
begin
    if not exists (select 1 from pg_policy
                   where polrelid = 'app.rollback_history_held'::regclass and polname = 'owner_all') then
        create policy owner_all on app.rollback_history_held as permissive for all to xp_migrator
            using (true) with check (true);
    end if;
    insert into app.rollback_history_held
    select h.*, now() from app.project_history h where h.kind = any (v_kinds)
    on conflict (id) do nothing;
    -- Only a row whose copy is the same in every column goes.
    delete from app.project_history h
    using app.rollback_history_held k
    where k.id = h.id and h.kind = any (v_kinds) and to_jsonb(k) - 'held_at' = to_jsonb(h);
    select count(*) into v_left from app.project_history h where h.kind = any (v_kinds);
    if v_left > 0 then
        raise exception 'set_aside: % history rows differ from their copy in app.rollback_history_held; nothing was changed', v_left;
    end if;
end
$$;
commit;

select format('history rows about pauses and moved dates set aside: %s (projects: %s)',
              count(*), count(distinct project_id))
from app.rollback_history_held;
