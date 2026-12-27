-- Round 2 of the 23 Dec audit: sales rules (area 2). Expand-only: the release before keeps
-- working on it (no new column; the functions it replaces keep their signatures and grants).
-- Locks are waited for at most 3 s, so a slow reader cannot stall the site behind this migration.
--
-- A correction to 0141's header (D11): a repeated miss logged by hand is uncounted in the
-- half-day on the LEAD's clock (its time zone, else its country's), not the rep's, the same clock
-- its tries are counted on; the first miss may have been logged by hand or made through the
-- portal (data #2, sdr #11).
--
-- 1. Bulk status entries written before #54 (data #1): 0141 found them only when they carried
--    `no_call`, which the bulk change wrote only from #54 on. Every status entry written with a
--    bulk status change's audit entry (same studio, person and instant) is tagged `bulk` and
--    `no_call`, so team Numbers, the board and My numbers leave it out. Idempotent: run the same
--    UPDATE once more after the deploy, for bulk changes the release before made meanwhile.
-- 2. My numbers' calls (`sales_rep_calls`) leave out `bulk` entries as well: copied exactly from
--    0141, with only `'bulk'` added to the list.
-- 2b. Never-reached leads the old "Call back on…" made a Call back (B20, the owner, 27 Dec; round
--    6, 1.5: data #2). Before B9, a miss with "Call back on…" on a New, Fresh, No response (or
--    Not contactable, No number found) lead made it CB, which never parks. Such a lead (the
--    latest status or call entry that changed its status is that unanswered call, to CB, and
--    nobody reached it since: later misses at CB keep it a lead nobody reached; nor did it write
--    on WhatsApp or by email since, and no reply of its waits) goes back to No response, keeping
--    its day if it had one, with one history entry marked as the rule's (`rule` b9_backfill: no
--    call, not undone by hand, counted in no Numbers). A lead with no day gets a retry now, so it
--    is on its rep's Today. Its tries are recounted as D11 counts them (round 7, 2.1: data #3):
--    one per half-day of the lead's clock with an unanswered call of anyone's (calls before 0141
--    are all `counted`), since the last answered call or the last change of its rep, whichever is
--    later, and at most the studio's retry limit less one, so every lead moved gets one real try
--    before it parks. A Bring back to the same rep left no trace before this release, so it can't
--    reset them: the limit caps those. deploy/sql/b20-call-backs.sql re-runs the same move
--    after the api roll. Runs before part 3,
--    which zeroes the tries of every open lead at CB. Idempotent: a lead moved back is at NR,
--    with that entry as its latest change.
-- 3. Qualified leads the old rule parked (sdr #6): an open lead at a status that counts no tries
--    (anything but UNKNOWN, FU, NR and NC) is out of Parked, with its tries back to 0 and no
--    retry date (data #2, round 3: the old wrap-up's retry kept it under "Try again" every day).
--    Nothing would ever move it on: the reshuffle now refuses a qualified lead.
-- 4. Qualified leads the old rule moved to another SDR (B2, the owner, 24 Dec: back
--    automatically): a lead that was qualified when the rule moved it, is open and still with the
--    rep the rule moved it to, and that rep has not worked since (no status, call, WhatsApp or
--    email entry of theirs after the move: a live WhatsApp conversation is work, data #10, round
--    4), goes back to the rep it was moved from, when that rep is still an
--    active SDR of the lead's market; with an Owner entry on its history and an audit entry
--    (`sales.owner_changed`, reason `moved_back`). A lead moved while nobody had reached it, and
--    qualified by the new rep since, stays with the new rep (data #1, round 3). Only the rule's
--    own moves count (no actor; sec #6). Live had none on 23 Dec.
-- 5. The board's "closed by taking away the last number" (D13) counts only closes marked
--    `emptied`, which the release before never wrote (data #8.2, round 3). The release before
--    wrote no entry for a removed number either, so a close is marked when it is the rule's
--    no-mobile close made by a person, the only entry on the lead at that instant (a close after a
--    call, a status change, a bulk change or its Undo shares its instant with that entry), on a
--    lead a rep has taken a number from. Idempotent.
-- 6. Not contactable is a closed status (the owner's rule), but 0132's seed made it open, and no
--    migration closed it (round 4, item 2.7): the NC status is closed, and every lead at NC is
--    closed, with no retry and not parked, as a status change to a closed status leaves it. No
--    history entry: nobody changed the lead. Changes nothing where NC is closed already.
--    Round 5 (1.3, 1.4): the lead's next action goes too (date, time, action, what was waited
--    for) and its tries go back to 0, as a status change to a closed status leaves them; a new
--    studio is seeded with NC closed (`app.sales_seed_studio`, from 0132's body, only NC's lane
--    changes), so a server installed from scratch and every test database match production.
-- 7. A status moved to the closed lane (`app.sales_status_relane`, from 0090's body) takes its
--    leads out of Parked as well, and clears the next action and what was waited for with the
--    date (round 5, 1.3: data #3): the leads of a closed status are never parked for good. Their
--    tries go back to 0 too, as a status change to a closed status leaves them and as part 6
--    leaves NC's (round 6, 1.3: data #3): reopened later, a lead starts again. A lead an earlier
--    relane closed with its tries has them cleared here once (invariant SA11). Idempotent.

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. Bulk entries before #54
------------------------------------------------------------------------------------------
update app.sales_timeline t
   set data = t.data || '{"bulk": true, "no_call": true}'::jsonb
  from app.audit_events a
 where a.action = 'sales.bulk_changed'
   and a.data -> 'change' ->> 'kind' = 'status'
   and a.studio_id = t.studio_id
   and a.actor_user_id = t.actor_id
   and a.at = t.at
   and t.kind = 'status'
   and not (t.data ? 'bulk' and t.data ? 'no_call');

------------------------------------------------------------------------------------------
-- 2. My numbers' calls (only `'bulk'` is new)
------------------------------------------------------------------------------------------
create or replace function app.sales_rep_calls(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns table (d date, person_id uuid, answered boolean, talk_s int, outcome text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as materialized (select app.sales_rep_tz(p_studio, p_rep) as tz),
    dialled as (
        select (c.started_at at time zone z.tz)::date as d, c.person_id,
               coalesce(c.result = 'answered', false) as answered, c.talk_s,
               t.data ->> 'to' as outcome
        from z
        cross join app.sales_calls c
        left join app.sales_timeline t on t.id = c.timeline_id and t.studio_id = c.studio_id
        where app.sales_rep_numbers_allowed(p_studio, p_rep)
          and c.studio_id = p_studio and c.rep_id = p_rep and c.direction = 'out'
          and c.counted
          -- Padded a day each side so the (studio, rep, started_at) index serves any zone.
          and c.started_at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and c.started_at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and (c.started_at at time zone z.tz)::date between p_from and p_to
    ),
    changed as (
        select (t.at at time zone z.tz)::date as d, t.person_id, t.data ->> 'to' as status,
               t.at, t.id
        from z
        cross join app.sales_timeline t
        where app.sales_rep_numbers_allowed(p_studio, p_rep)
          and t.studio_id = p_studio and t.kind = 'status' and t.actor_id = p_rep
          and t.data ->> 'to' is not null
          and not t.data ?| array['removed', 'lane_changed', 'undo_of', 'no_call', 'bulk']
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and (t.at at time zone z.tz)::date between p_from and p_to
    ),
    by_phone as (
        select distinct on (s.d, s.person_id)
               s.d, s.person_id, s.status not in ('NR', 'NC') as answered,
               null::int as talk_s, s.status as outcome
        from changed s
        where not exists (select 1 from dialled x where x.d = s.d and x.person_id = s.person_id)
        order by s.d, s.person_id, s.at desc, s.id desc
    )
    select * from dialled
    union all
    select * from by_phone
$$;

------------------------------------------------------------------------------------------
-- 2b. Never-reached leads the old "Call back on…" made CB: back to No response (B20)
------------------------------------------------------------------------------------------
-- A function of this session only (pg_temp: nothing stays in the schema). deploy/sql/
-- b20-call-backs.sql holds the very same function, character for character (a test compares
-- them), and runs it again after the api roll (and after a rollback) for what the release before
-- writes meanwhile: `p_since` limits it to CB entries written after that instant (-infinity
-- here: every one). It returns how many leads it moved.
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

select pg_temp.sales_b20_call_backs('-infinity');
drop function pg_temp.sales_b20_call_backs(timestamptz);

------------------------------------------------------------------------------------------
-- 3. Qualified leads the old rule parked
------------------------------------------------------------------------------------------
update app.sales_people
   set parked_at = null, tries = 0, next_try_at = null
 where lane <> 'closed'
   and status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
   and (parked_at is not null or tries <> 0 or next_try_at is not null);

------------------------------------------------------------------------------------------
-- 4. Qualified leads the old rule moved: back to their rep
------------------------------------------------------------------------------------------
with moved as (
    -- Each lead's latest move by the rule (a system move: no actor).
    select distinct on (p.id)
           p.id as person_id, p.studio_id, p.company_id, p.owner_id, p.market,
           a.at as moved_at,
           (a.data ->> 'from')::uuid as back_to,
           (a.data ->> 'to')::uuid as moved_to
    from app.sales_people p
    join app.audit_events a
      on a.studio_id = p.studio_id and a.target_id = p.id
     and a.action = 'sales.owner_changed' and a.target_type = 'sales_person'
     and a.data ->> 'reason' = 'no_answer'
     and a.actor_user_id is null
    where p.reshuffled_at is not null
      and p.lane <> 'closed'
      and p.status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
    order by p.id, a.at desc, a.id desc
),
back as (
    select m.person_id, m.studio_id, m.company_id, m.moved_to, m.back_to,
           u.display_name as back_name,
           coalesce(n.display_name, 'a former rep') as moved_name
    from moved m
    join app.users u
      on u.id = m.back_to and u.studio_id = m.studio_id and u.status = 'active'
    left join app.users n on n.id = m.moved_to
    -- Still with the rep the rule gave it to (nobody has moved it since).
    where m.owner_id = m.moved_to
      -- Qualified when the rule moved it: its latest status or call entry up to the move left it
      -- at a status that counts no tries (none at all: it was untouched).
      and coalesce((select t.data ->> 'to' from app.sales_timeline t
                    where t.person_id = m.person_id and t.kind in ('status', 'call')
                      and t.at <= m.moved_at
                    order by t.at desc, t.id desc limit 1), 'UNKNOWN')
          <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
      -- The rep it was moved to has not worked it since (deploy/sql/reshuffled-and-worked.sql
      -- counts the same work).
      and not exists (select 1 from app.sales_timeline t
                      where t.person_id = m.person_id
                        and t.kind in ('status', 'call', 'whatsapp', 'email')
                        and t.actor_id = m.moved_to and t.at > m.moved_at)
      -- The rep it goes back to is still an SDR (a sales grant that may use sales), of the
      -- lead's market.
      and exists (select 1 from app.sales_grants g
                  join app.role_capabilities rc
                    on rc.role_id = g.role_id and rc.cap_key = 'sales.use'
                  where g.user_id = m.back_to and g.studio_id = m.studio_id)
      and exists (select 1 from app.sales_rep_markets rm
                  where rm.user_id = m.back_to and rm.studio_id = m.studio_id
                    and rm.market = m.market)
),
moved_back as (
    update app.sales_people p
       set owner_id = b.back_to, reshuffled_at = null, parked_at = null, tries = 0,
           next_try_at = null, updated_at = now()
      from back b
     where p.id = b.person_id
       -- Re-checked on the row itself: a change the release before commits meanwhile wins.
       and p.owner_id = b.moved_to
       and p.lane <> 'closed'
    returning b.person_id, b.studio_id, b.company_id, b.moved_to, b.back_to, b.back_name,
              b.moved_name
),
entries as (
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data, ref_id)
    select studio_id, person_id, now(), null, 'owner',
           'Moved back from ' || moved_name || ' to ' || back_name
               || ': a qualified lead stays with its rep',
           jsonb_build_object('from', moved_to, 'to', back_to, 'company_id', company_id,
                              'reason', 'moved_back'),
           company_id
    from moved_back
    returning 1
)
insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
select studio_id, null, 'sales.owner_changed', 'sales_person', person_id,
       jsonb_build_object('from', moved_to, 'to', back_to, 'reason', 'moved_back',
                          'person_id', person_id),
       now()
from moved_back;

------------------------------------------------------------------------------------------
-- 5. The D13 count: no-mobile closes made by taking away the last number
------------------------------------------------------------------------------------------
update app.sales_timeline t
   set data = t.data || '{"emptied": true}'::jsonb
 where t.kind = 'status'
   and t.data ->> 'rule' = 'no_mobile'
   and t.actor_id is not null
   and not t.data ? 'emptied'
   and exists (select 1 from app.sales_people p
               where p.id = t.person_id and cardinality(p.hand_removed_phones) > 0)
   and not exists (select 1 from app.sales_timeline o
                   where o.person_id = t.person_id and o.at = t.at and o.id <> t.id);

------------------------------------------------------------------------------------------
-- 6. Not contactable is closed
------------------------------------------------------------------------------------------
update app.sales_statuses set lane = 'closed' where code = 'NC' and lane <> 'closed';

update app.sales_people p
   set lane = 'closed', next_try_at = null, parked_at = null, tries = 0,
       follow_up_on = null, follow_up_time = null, follow_up_action = null, waiting_for = null
  from app.sales_statuses s
 where s.studio_id = p.studio_id and s.code = p.status
   and p.status = 'NC' and s.lane = 'closed'
   and (p.lane <> 'closed' or p.next_try_at is not null or p.parked_at is not null
        or p.tries <> 0 or p.follow_up_on is not null or p.follow_up_time is not null
        or p.follow_up_action is not null or p.waiting_for is not null);

-- The seed of a new studio (0132's, with NC closed; nothing else changes).
create or replace function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    insert into app.sales_statuses
        (studio_id, code, short_code, label, lane, colour, needs_follow_up, position,
         quick_button, builtin, hidden)
    select p_studio, v.code, v.short_code, v.label, v.lane, v.colour, v.fu, v.pos, v.quick, true,
           v.code = 'UNKNOWN'
    from (values
        ('UNKNOWN',       'NEW',        'New lead',                'working', 'gray',      false,  0, false),
        ('NC',            'NC',         'Not contactable',         'closed',  'blue',      false,  1, false),
        ('CB',            'CB',         'Call back',               'working', 'yellow',    true,   2, true),
        ('FU',            'FU',         'Fresh Unqualified Lead',  'working', 'orange',    false,  3, false),
        ('FP',            'FP',         'Future prospect',         'working', 'turquoise', true,   4, true),
        ('FOK',           'FOK',        'Find other KDM',          'working', 'green',     false,  5, true),
        ('MB',            'MB',         'Mail brochure',           'working', 'green',     true,   6, false),
        ('DC',            'DC',         'Discovery call done',     'working', 'red',       false,  7, true),
        ('NR',            'NR',         'No response',             'working', 'gray',      false,  8, false),
        ('MS',            'MS',         'Meeting scheduled',       'meeting', 'pink',      false,  9, true),
        ('CO',            'CO',         'Company onboarded',       'closed',  'purple',    false, 10, false),
        ('NI',            'NI',         'Not interested',          'closed',  'red',       false, 11, true),
        ('NNF',           'NNF',        'No number found',         'closed',  'gray',      false, 12, false),
        ('NS',            'NS',         'NS',                      'closed',  'gray',      false, 13, false),
        ('IN',            'IN',         'International number',    'closed',  'purple',    false, 14, false),
        ('IRRELEVANT',    'IRRELEVANT', 'Irrelevant',              'closed',  'gray',      false, 15, false),
        ('LO',            'LO',         'Left org',                'closed',  'red',       false, 16, false),
        ('UNFIT',         'UNFIT',      'Unfit',                   'closed',  'red',       false, 17, false),
        ('RE',            'RE',         'Repetitive entry',        'closed',  'orange',    false, 18, false),
        ('DC_IRRELEVANT', 'DC_IRREL',   'DC irrelevant',           'closed',  'gray',      false, 19, false),
        ('COLD',          'COLD',       'Cold',                    'closed',  'sky',       false, 20, false)
    ) as v (code, short_code, label, lane, colour, fu, pos, quick)
    on conflict (studio_id, code) do nothing
$$;
revoke all on function app.sales_seed_studio(uuid) from public;
grant execute on function app.sales_seed_studio(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 7. A status moved to the closed lane takes its leads out of Parked (0090's body; only the
--    next action, what was waited for, the park and the tries are new in the update)
------------------------------------------------------------------------------------------
create or replace function app.sales_status_relane(p_code text, p_lane text, p_at timestamptz)
returns table (moved_person uuid, moved_owner uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_actor uuid := app.current_user_id();
    v_status app.sales_statuses;
    v_ids uuid[] := '{}';
    v_owners uuid[] := '{}';
begin
    if v_studio is null or not app.sales_has_cap('sales.settings') then
        raise exception 'sales_not_found' using errcode = 'P0002';
    end if;
    if p_code in ('UNKNOWN', 'NR', 'RE', 'NNF', 'MS', 'CO', 'DC', 'FU', 'CB') then
        raise exception 'lane_fixed' using errcode = '23514';
    end if;
    select * into v_status from app.sales_statuses
    where studio_id = v_studio and code = p_code for no key update;
    if not found then
        raise exception 'sales_not_found' using errcode = 'P0002';
    end if;
    if p_lane = v_status.lane then
        return;
    end if;
    if p_lane = 'meeting' and exists (select 1 from app.sales_people
                                      where studio_id = v_studio and status = p_code) then
        raise exception 'meeting_lane_has_people' using errcode = '23514';
    end if;
    update app.sales_statuses set lane = p_lane where studio_id = v_studio and code = p_code;
    with moved as (
        update app.sales_people p
        set lane = p_lane,
            follow_up_on = case when p_lane = 'closed' then null else p.follow_up_on end,
            follow_up_time = case when p_lane = 'closed' then null else p.follow_up_time end,
            follow_up_action = case when p_lane = 'closed' then null else p.follow_up_action end,
            waiting_for = case when p_lane = 'closed' then null else p.waiting_for end,
            next_try_at = case when p_lane = 'closed' then null else p.next_try_at end,
            parked_at = case when p_lane = 'closed' then null else p.parked_at end,
            tries = case when p_lane = 'closed' then 0 else p.tries end,
            last_activity_at = greatest(p.last_activity_at, p_at),
            updated_at = p_at
        where p.studio_id = v_studio and p.status = p_code
        returning p.id, p.owner_id
    )
    select coalesce(array_agg(m.id), '{}'), coalesce(array_agg(m.owner_id), '{}')
    into v_ids, v_owners
    from moved m;
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select v_studio, i, p_at, v_actor, 'status',
           case when p_lane = 'closed'
                then format('%s now counts as closed: the follow-up and next try were cleared',
                            v_status.label)
                else format('%s now counts as %s', v_status.label, p_lane)
           end,
           jsonb_build_object('from', v_status.code, 'to', v_status.code,
                              'from_label', v_status.label, 'to_label', v_status.label,
                              'lane_from', v_status.lane, 'lane_to', p_lane,
                              'lane_changed', true)
    from unnest(v_ids) as i;
    return query select * from unnest(v_ids, v_owners);
end
$$;
revoke all on function app.sales_status_relane(text, text, timestamptz) from public;
grant execute on function app.sales_status_relane(text, text, timestamptz) to xp_app;

-- Leads an earlier relane closed with their tries (round 6, 1.3).
update app.sales_people set tries = 0 where lane = 'closed' and tries <> 0;

