-- Integration (Wave 2, task I3 step 4): speed at full size (100,000 people, 150,000 calls).
-- Two misses of design §14, each fixed with the smallest change:
--
-- 1. People search (lane A). LIKE is not leakproof, so under row-level security the planner
--    may not use the trigram indexes of 0052/0056: every branch of the search read the whole
--    table (and every phone, with the policy's person check per row), 0.9-1.4 s for part of a
--    number or a common name part. This definer function finds the matches through the indexes
--    and keeps only the people the caller may see (the people policy's own test), and the list
--    query, still under row-level security, reads just those.
--
-- 2. The Inbox count (lane D). app.sales_inbox_visible was called once per waiting row, each
--    call looking up the caller's capabilities again (145 ms for the sales lead's 1,000 rows).
--    The count now asks once per query: the same rules as app.sales_inbox_visible, inlined.

------------------------------------------------------------------------------------------
-- People search
------------------------------------------------------------------------------------------
-- The visible people whose name, email or company name is like `p_like` (already escaped for
-- `escape '\'`, with its `%`), or one of whose numbers holds the digits `p_digits` (null: the
-- term is not part of a number). Ids only; the caller's own studio and sales.use only.
create function app.sales_people_search_ids(p_like text, p_digits text) returns setof uuid
language sql stable security definer rows 200
set search_path = app, pg_temp
as $$
    select p.id
    from (
        select id from app.sales_people where lower(name) like p_like escape '\'
        union
        select id from app.sales_people where lower(email::text) like p_like escape '\'
        union
        select p2.id from app.sales_people p2
        join app.sales_companies c2 on c2.id = p2.company_id
        where lower(c2.name) like p_like escape '\'
        union
        select person_id from app.sales_phones
        where p_digits is not null and e164 like '%' || p_digits || '%'
    ) m
    join app.sales_people p on p.id = m.id
    where p.studio_id = (select app.sales_studio_id())
      and (select app.sales_has_cap('sales.use'))
      and ((select app.sales_sees_all())
           or p.owner_id in (select app.sales_visible_owner_ids())
           or p.id in (select app.sales_extra_person_ids()))
$$;
revoke all on function app.sales_people_search_ids(text, text) from public;
grant execute on function app.sales_people_search_ids(text, text) to xp_app;

------------------------------------------------------------------------------------------
-- Inbox count
------------------------------------------------------------------------------------------
create or replace function app.sales_inbox_count(p_filter text) returns integer
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*)::integer
    from app.sales_people p
    where p.studio_id = (select app.sales_studio_id())
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and (select app.sales_has_cap('sales.use'))
      and coalesce(
          case p_filter
              when 'mine' then p.owner_id = (select app.current_user_id())
              when 'unassigned' then p.owner_id is null
              when 'all' then (select app.sales_sees_all())
              else p.owner_id = (select app.current_user_id()) or p.owner_id is null
          end, false)
$$;
