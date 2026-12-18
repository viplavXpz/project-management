-- Rolling forward again over migration 0128: put back the history rows that
-- set-aside-delay-history.sql set aside, exactly as they were (ids, times and order included), and
-- drop the holding table. Run it once the release that knows the kinds serves the pages.
--
-- deploy/release.sh runs it. By hand (deploy/backup/README.md, section 3):
--   xp exec -T postgres psql -U postgres -d xperienz -v ON_ERROR_STOP=1 -qtA -f - \
--       < deploy/rollback/put-back-delay-history.sql
--
-- Nobody is told again: a history row normally sends its email (0028's trigger), so that trigger is
-- off while the rows go back, in this transaction alone. All or nothing, and safe to run again:
-- with nothing set aside it changes nothing.
begin;
set local role xp_migrator;
set local lock_timeout = '10s';
set local client_min_messages = warning;

do $$
declare
    v_rows bigint;
    v_wrong bigint;
begin
    if to_regclass('app.rollback_history_held') is null then
        perform set_config('xp.put_back', 'nothing was set aside', false);
        return;
    end if;
    alter table app.project_history disable trigger project_history_notify;
    insert into app.project_history
        (id, studio_id, project_id, kind, at, happened_on, actor_side, actor_id, on_behalf_id,
         subject_id, facts, seq)
    overriding system value
    select id, studio_id, project_id, kind, at, happened_on, actor_side, actor_id, on_behalf_id,
           subject_id, facts, seq
    from app.rollback_history_held order by seq
    on conflict (id) do nothing;
    alter table app.project_history enable trigger project_history_notify;

    select count(*), count(*) filter (where h.id is null or to_jsonb(h) <> to_jsonb(k) - 'held_at')
    into v_rows, v_wrong
    from app.rollback_history_held k left join app.project_history h on h.id = k.id;
    if v_wrong > 0 then
        raise exception 'put_back: % of % history rows would not be as they were; nothing was changed', v_wrong, v_rows;
    end if;

    -- The older notifier took the waiting emails it does not know again and again without sending
    -- them, and every time counted as a try: the next one would give them up.
    update app.notify_sends set attempts = 0
    where event in ('dates_moved', 'project_paused', 'project_resumed', 'late_warning')
      and status in ('held', 'queued', 'sending');

    drop table app.rollback_history_held;
    perform set_config('xp.put_back',
        format('history rows about pauses and moved dates put back: %s', v_rows), false);
end
$$;
commit;

select current_setting('xp.put_back');
