-- Run by deploy/release.sh after the new api serves, and by deploy/rollback.sh after the old one
-- does again. B20 (part 2b of migration 0144_audit_r2_sales_rules.sql), once more: the release
-- before still makes a never-reached lead a Call back when a rep misses it with "Call back on…",
-- between the migration and the new api (or after a rollback). The very same move (the function
-- below is 0144's, character for character: db test `old_call_back_tries_follow_d11_for_calls_
-- before_0141` compares them), limited to Call backs written after 0144 ran, so nothing the
-- migration already settled, and no choice a rep made before it, is looked at again. Idempotent:
-- a lead moved back is at No response. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints how many leads it moved back.
-- On a database 0144 never reached (a release that stopped at an earlier migration, then rolled
-- back) it says so and changes nothing: 0144 itself moves them when it runs. Without a readable
-- migrations table it can't tell when 0144 ran, so it changes nothing either. Plain SQL, no psql
-- meta-commands; the function lives in this session only (pg_temp).
-- When 0144 ran, read as the caller (postgres) before the role changes: the migrations table
-- belongs to whoever migrated.
do $check$
declare
    ran timestamptz;
begin
    if to_regclass('public._sqlx_migrations') is not null
       and has_table_privilege('public._sqlx_migrations', 'select') then
        execute 'select installed_on from public._sqlx_migrations where version = 144 and success'
            into ran;
    end if;
    perform set_config('xp.b20_since', coalesce(ran::text, ''), false);
end
$check$;
set role xp_migrator;
set lock_timeout = '3s';
create or replace function pg_temp.sales_b20_call_backs(p_since timestamptz) returns bigint
language sql volatile
set search_path = app, pg_temp
as $$
    with zones as materialized (select name from pg_timezone_names),
    latest as (
        -- Each open lead at CB with the latest status or call entry that changed its status (the
        -- one that made it CB; a later miss or a new day at CB changes none).
        select p.id as person_id, p.studio_id, p.follow_up_on, p.time_zone, p.country::text,
               p.needs_whatsapp_at, p.needs_email_at, t.kind, t.at as cb_at, t.data as cb
        from app.sales_people p
        cross join lateral (
            select x.kind, x.at, x.data from app.sales_timeline x
            where x.person_id = p.id and x.kind in ('status', 'call')
              and x.data ->> 'from' is distinct from x.data ->> 'to'
            order by x.at desc, x.id desc limit 1
        ) t
        where p.status = 'CB' and p.lane <> 'closed'
    ),
    found as (
        select l.person_id, l.studio_id,
               -- The lead's clock (D11): its own zone, else its country's, else India's.
               coalesce((select z.name from zones z where z.name = l.time_zone limit 1),
                        (select c.zone from (values
                  ('AE', 'Asia/Dubai'), ('AR', 'America/Argentina/Buenos_Aires'),
                  ('AT', 'Europe/Vienna'), ('AU', 'Australia/Sydney'), ('BD', 'Asia/Dhaka'),
                  ('BE', 'Europe/Brussels'), ('BH', 'Asia/Bahrain'), ('BR', 'America/Sao_Paulo'),
                  ('CA', 'America/Toronto'), ('CH', 'Europe/Zurich'), ('CL', 'America/Santiago'),
                  ('CN', 'Asia/Shanghai'), ('CO', 'America/Bogota'), ('CZ', 'Europe/Prague'),
                  ('DE', 'Europe/Berlin'), ('DK', 'Europe/Copenhagen'), ('EG', 'Africa/Cairo'),
                  ('ES', 'Europe/Madrid'), ('FI', 'Europe/Helsinki'), ('FR', 'Europe/Paris'),
                  ('GB', 'Europe/London'), ('GR', 'Europe/Athens'), ('HK', 'Asia/Hong_Kong'),
                  ('ID', 'Asia/Jakarta'), ('IE', 'Europe/Dublin'), ('IL', 'Asia/Jerusalem'),
                  ('IN', 'Asia/Kolkata'), ('IT', 'Europe/Rome'), ('JP', 'Asia/Tokyo'),
                  ('KE', 'Africa/Nairobi'), ('KR', 'Asia/Seoul'), ('KW', 'Asia/Kuwait'),
                  ('LK', 'Asia/Colombo'), ('MX', 'America/Mexico_City'),
                  ('MY', 'Asia/Kuala_Lumpur'), ('NG', 'Africa/Lagos'), ('NL', 'Europe/Amsterdam'),
                  ('NO', 'Europe/Oslo'), ('NP', 'Asia/Kathmandu'), ('NZ', 'Pacific/Auckland'),
                  ('OM', 'Asia/Muscat'), ('PH', 'Asia/Manila'), ('PK', 'Asia/Karachi'),
                  ('PL', 'Europe/Warsaw'), ('PT', 'Europe/Lisbon'), ('QA', 'Asia/Qatar'),
                  ('RU', 'Europe/Moscow'), ('SA', 'Asia/Riyadh'), ('SE', 'Europe/Stockholm'),
                  ('SG', 'Asia/Singapore'), ('TH', 'Asia/Bangkok'), ('TR', 'Europe/Istanbul'),
                  ('TW', 'Asia/Taipei'), ('UA', 'Europe/Kyiv'), ('US', 'America/New_York'),
                  ('VN', 'Asia/Ho_Chi_Minh'), ('ZA', 'Africa/Johannesburg')
                        ) as c (code, zone) where c.code = l.country),
                        'Asia/Kolkata') as tz,
               -- Tries start again after the last time someone reached the lead and after the
               -- last change of its rep (a manager's move, Bring back to another rep, the old
               -- rule's reshuffle): each started it afresh.
               greatest((select max(a.started_at) from app.sales_calls a
                         where a.person_id = l.person_id and a.result = 'answered'),
                        (select max(x.at) from app.sales_timeline x
                         where x.person_id = l.person_id and x.kind = 'call'
                           and x.data ->> 'connected' = 'true'),
                        (select max(x.at) from app.sales_timeline x
                         where x.person_id = l.person_id and x.kind = 'owner')) as since,
               -- One real try left before it parks: the studio's retry limit less one.
               greatest(coalesce((select (s.value ->> 'max_tries')::int from app.sales_settings s
                                  where s.studio_id = l.studio_id and s.key = 'day.retry'), 5) - 1,
                        0) as cap
        from latest l
        where l.kind = 'call'
          and l.cb_at > p_since
          and l.cb ->> 'connected' = 'false'
          and l.cb ->> 'from' in ('UNKNOWN', 'FU', 'NR', 'NC', 'NNF')
          and l.cb ->> 'to' = 'CB'
          -- Nobody reached the lead since: no answered call, and no call entry saved as answered.
          and not exists (select 1 from app.sales_calls a
                          where a.person_id = l.person_id and a.result = 'answered'
                            and a.started_at > l.cb_at)
          and not exists (select 1 from app.sales_timeline x
                          where x.person_id = l.person_id and x.kind = 'call' and x.at > l.cb_at
                            and x.data ->> 'connected' = 'true')
          -- Nor did the lead write since (a WhatsApp message or an email that is no automatic
          -- reply), and no reply waits: the Call back may be the rep's answer to it.
          and l.needs_whatsapp_at is null and l.needs_email_at is null
          and not exists (select 1 from app.sales_wa_messages w
                          where w.person_id = l.person_id and w.direction = 'in'
                            and w.at > l.cb_at)
          and not exists (select 1 from app.sales_timeline x
                          where x.person_id = l.person_id and x.kind = 'email' and x.at > l.cb_at
                            and x.data ->> 'direction' = 'in'
                            and coalesce(x.data ->> 'auto_reply', 'false') <> 'true')
    ),
    tried as (
        -- D11 on every call, those made before 0141 too (all counted then): one try per
        -- half-day of the lead's clock (midnight to 13:00, 13:00 to midnight), whoever called.
        select f.person_id, f.studio_id,
               least(f.cap,
                     (select count(distinct
                                 date_trunc('day', c.started_at at time zone f.tz)
                                 + case when (c.started_at at time zone f.tz)::time >= '13:00'
                                        then interval '13 hours' else interval '0' end)
                      from app.sales_calls c
                      where c.person_id = f.person_id and c.direction = 'out'
                        and c.result is distinct from 'answered'
                        and c.started_at > coalesce(f.since, '-infinity'::timestamptz)))::int
                   as tries
        from found f
    ),
    moved as (
        update app.sales_people p
           set status = 'NR', lane = s.lane, tries = f.tries, parked_at = null,
               next_try_at = case when p.follow_up_on is null then now() end,
               updated_at = now()
          from tried f
          join app.sales_statuses s on s.studio_id = f.studio_id and s.code = 'NR'
         where p.id = f.person_id
           -- Re-checked on the row itself: a change the release before commits meanwhile wins.
           and p.status = 'CB' and p.lane <> 'closed'
        returning p.id, p.studio_id, p.follow_up_on, p.tries
    ),
    entries as (
        insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
        select m.studio_id, m.id, now(), null, 'status',
               coalesce(cb.label, 'Call back') || ' → ' || coalesce(nr.label, 'No response')
                   || ': never reached, so it goes back to No response'
                   || case when m.follow_up_on is not null then ' and keeps its day' else '' end,
               jsonb_build_object('from', 'CB', 'to', 'NR',
                                  'from_label', coalesce(cb.label, 'Call back'),
                                  'to_label', coalesce(nr.label, 'No response'),
                                  'follow_up_on', m.follow_up_on, 'tries', m.tries,
                                  'rule', 'b9_backfill', 'reason', 'b9_backfill', 'no_call', true)
        from moved m
        left join app.sales_statuses cb on cb.studio_id = m.studio_id and cb.code = 'CB'
        left join app.sales_statuses nr on nr.studio_id = m.studio_id and nr.code = 'NR'
        returning 1
    )
    select count(*) from entries
$$;
do $b20$
declare
    n bigint;
begin
    if current_setting('xp.b20_since') = '' then
        perform set_config('xp.b20',
            'b20-call-backs skipped: migration 0144 has not run (it moves these leads itself when it does)',
            false);
        return;
    end if;
    -- A minute before: an entry the release before saved while 0144 ran is looked at too (the
    -- migration may not have seen it; one it saw comes out the same).
    select pg_temp.sales_b20_call_backs(current_setting('xp.b20_since')::timestamptz
                                    - interval '1 minute')
      into n;
    perform set_config('xp.b20', n || ' never-reached Call backs moved back to No response', false);
end
$b20$;
drop function pg_temp.sales_b20_call_backs(timestamptz);
select current_setting('xp.b20');
