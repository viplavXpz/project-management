-- While a rep is away, their leads' replies reach the colleague covering for them (audit 23 Dec,
-- finding sdr #22). Until now a covered lead counted as covered only while its follow-up or retry
-- fell due inside the cover, and the Inbox showed a rep only their own leads: a lead with no date
-- who replied (WhatsApp, email, or a call back) reached nobody until the rep came back.
--
-- 1. A covered lead with something waiting in the Inbox (a WhatsApp, an email or a missed call)
--    is covered too: it is on the covering rep's Today (under Replied) and theirs to open.
-- 2. The Inbox ("Mine and unassigned", and "Mine") shows the covering rep those leads, and its
--    count counts them.
--
-- Expand-only: `create or replace` with the same signatures as 0057 and 0136, so the release
-- before keeps working and the grants stay. Each body is the one before with only the cover
-- lines added. Each replace waits at most 3 s for a lock, so a slow reader cannot stall the site
-- behind this.

set local lock_timeout = '3s';

create or replace function app.sales_cover_person_ids(p_rep uuid) returns setof uuid
language sql stable security definer rows 10
set search_path = app, pg_temp
as $$
    select p.id
    from app.sales_cover c
    join app.sales_people p on p.studio_id = c.studio_id and p.owner_id = c.covered_rep
    where c.covering_rep = p_rep
      and c.active
      and c.studio_id = app.sales_studio_id()
      and (p_rep = app.current_user_id() or app.sales_sees_all())
      and p.lane <> 'closed'
      and p.parked_at is null
      and (p.follow_up_on <= c.to_on or p.next_try_at < c.until_at
           or p.needs_whatsapp_at is not null or p.needs_email_at is not null
           or p.needs_call_at is not null)
$$;

create or replace function app.sales_inbox_rows(
    p_filter text, p_channel text, p_after timestamptz, p_after_id uuid, p_limit int)
returns table (
    person_id uuid, name text, company_name text, owner_id uuid,
    needs_whatsapp_at timestamptz, needs_email_at timestamptz, needs_call_at timestamptz,
    needs_whatsapp_last_at timestamptz, needs_email_last_at timestamptz, needs_call_last_at timestamptz,
    needs_preview text, waiting_since timestamptz,
    do_not_contact boolean, whatsapp_opt_out boolean,
    main_phone_id uuid, main_phone text, main_phone_valid boolean)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id, p.name, c.name, p.owner_id,
           p.needs_whatsapp_at, p.needs_email_at, p.needs_call_at,
           p.needs_whatsapp_last_at, p.needs_email_last_at, p.needs_call_last_at,
           p.needs_preview, w.since,
           p.do_not_contact, p.whatsapp_opt_out, ph.id, ph.e164, ph.valid
    from app.sales_people p
    left join app.companies c on c.id = p.company_id
    left join app.sales_phones ph on ph.person_id = p.id and ph.is_main
    cross join lateral (
        select case p_channel
                   when 'whatsapp' then p.needs_whatsapp_at
                   when 'email' then p.needs_email_at
                   when 'call' then p.needs_call_at
                   else least(p.needs_whatsapp_at, p.needs_email_at, p.needs_call_at)
               end as since) w
    where p.studio_id = app.sales_studio_id()
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and w.since is not null
      and (app.sales_inbox_visible(p_filter, p.owner_id, p.unknown_caller)
           -- The leads of a rep the caller covers for now (1 above), under Mine as under the usual.
           or (coalesce(p_filter, '') not in ('unassigned', 'all')
               and app.sales_has_cap('sales.use')
               and p.id in (select app.sales_cover_person_ids(app.current_user_id()))))
      and (p.owner_id is not null or app.sales_takes_market(p.market))
      and (p_after is null or (w.since, p.id) > (p_after, p_after_id))
    order by w.since, p.id
    limit least(greatest(coalesce(p_limit, 50), 1), 100)
$$;

create or replace function app.sales_inbox_count(p_filter text) returns integer
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*)::integer
    from app.sales_people p
    where p.studio_id = (select app.sales_studio_id())
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and (select app.sales_has_cap('sales.use'))
      and (coalesce(
              case p_filter
                  when 'mine' then p.owner_id = (select app.current_user_id())
                  when 'unassigned' then p.owner_id is null
                                         and (p.unknown_caller or (select app.sales_sees_all()))
                  when 'all' then (select app.sales_sees_all())
                  else p.owner_id = (select app.current_user_id())
                       or (p.owner_id is null and (p.unknown_caller or (select app.sales_sees_all())))
              end, false)
           or (coalesce(p_filter, '') not in ('unassigned', 'all')
               and p.id in (select app.sales_cover_person_ids((select app.current_user_id())))))
      and (p.owner_id is not null or (select app.sales_sees_all()) or app.sales_takes_market(p.market))
$$;
