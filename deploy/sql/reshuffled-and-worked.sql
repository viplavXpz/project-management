-- Read-only. Run BEFORE and right AFTER a release that carries migration 0144
-- (docs/operations/deploy.md, the release notes). Ids only, never names.
--
-- 1. One line per open, qualified lead that the old rule moved and whose new rep has worked it
--    since the move (a status, call, WhatsApp or email entry of theirs: the same work 0144
--    counts): `worked <lead id> rep <owner id>`. 0144 must leave these with the new rep.
--    A lead may leave this list for good reasons (a rep closed it, the manager moved it): a
--    shorter list after the release is no fault by itself (round 5, 9.8).
-- 2. The fault itself: a lead 0144 moved back (`sales.owner_changed`, reason `moved_back`)
--    although the rep the rule had given it to worked it after the rule's move:
--    `PROBLEM moved back though worked: <lead id> from <rep id>`. There are none before 0144.
-- 3. A last line with both counts; the second must be 0.
select 'worked ' || p.id || ' rep ' || coalesce(p.owner_id::text, 'none')
from app.sales_people p
where p.reshuffled_at is not null and p.lane <> 'closed'
  and p.status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
  and exists (select 1 from app.sales_timeline t
              where t.person_id = p.id and t.kind in ('status', 'call', 'whatsapp', 'email')
                and t.at > p.reshuffled_at and t.actor_id = p.owner_id)
order by p.id;

with back as (
    select a.target_id as person_id, (a.data ->> 'from')::uuid as moved_to, a.at as back_at,
           (select max(r.at) from app.audit_events r
             where r.studio_id = a.studio_id and r.target_id = a.target_id
               and r.target_type = 'sales_person' and r.action = 'sales.owner_changed'
               and r.data ->> 'reason' = 'no_answer' and r.actor_user_id is null
               and r.at < a.at) as moved_at
    from app.audit_events a
    where a.action = 'sales.owner_changed' and a.target_type = 'sales_person'
      and a.data ->> 'reason' = 'moved_back' and a.actor_user_id is null
)
select 'PROBLEM moved back though worked: ' || b.person_id || ' from ' || b.moved_to
from back b
where exists (select 1 from app.sales_timeline t
              where t.person_id = b.person_id and t.kind in ('status', 'call', 'whatsapp', 'email')
                and t.actor_id = b.moved_to and t.at > b.moved_at and t.at < b.back_at)
order by b.person_id;

with back as (
    select a.target_id as person_id, (a.data ->> 'from')::uuid as moved_to, a.at as back_at,
           (select max(r.at) from app.audit_events r
             where r.studio_id = a.studio_id and r.target_id = a.target_id
               and r.target_type = 'sales_person' and r.action = 'sales.owner_changed'
               and r.data ->> 'reason' = 'no_answer' and r.actor_user_id is null
               and r.at < a.at) as moved_at
    from app.audit_events a
    where a.action = 'sales.owner_changed' and a.target_type = 'sales_person'
      and a.data ->> 'reason' = 'moved_back' and a.actor_user_id is null
)
select (select count(*) from app.sales_people p
        where p.reshuffled_at is not null and p.lane <> 'closed'
          and p.status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
          and exists (select 1 from app.sales_timeline t
                      where t.person_id = p.id and t.kind in ('status', 'call', 'whatsapp', 'email')
                        and t.at > p.reshuffled_at and t.actor_id = p.owner_id))
       || ' worked reshuffled leads; '
       || (select count(*) from back b
           where exists (select 1 from app.sales_timeline t
                         where t.person_id = b.person_id
                           and t.kind in ('status', 'call', 'whatsapp', 'email')
                           and t.actor_id = b.moved_to and t.at > b.moved_at and t.at < b.back_at))
       || ' moved back though worked (must be 0)';
