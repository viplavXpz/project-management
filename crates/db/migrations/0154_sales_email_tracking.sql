------------------------------------------------------------------------------------------
-- Email tracking (29 Dec 2026): counts and a list of the emails reps send.
--
-- * sales_email_messages.reminder: a meeting reminder the portal sent by itself. It counts
--   nowhere. Filled for the reminders already sent from their timeline entries.
-- * An index for the sent emails by time.
-- * sales_email_counts: the numbers' "Emails sent", cut and gated as sales_numbers is.
--
-- Expand-only: the release before writes `reminder` false and reads none of this.
------------------------------------------------------------------------------------------
alter table app.sales_email_messages add column reminder boolean not null default false;

update app.sales_email_messages m set reminder = true
where exists (select 1 from app.sales_timeline t
              where t.ref_id = m.id and t.studio_id = m.studio_id and t.kind = 'email'
                and t.data ->> 'reminder' = 'true');

create index sales_email_messages_sent_idx on app.sales_email_messages (studio_id, at desc, id desc)
    where direction = 'out' and not reminder;

-- Emails sent on the IST days p_from..p_to by the sending rep, keyed as sales_numbers keys its
-- cuts (p_by, p_by || ':market'). One Gmail message counts once in a line, however many leads it
-- went to. A caller without the team's numbers gets their own by week.
create function app.sales_email_counts(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid,
                                       p_market text)
returns table (k text, label text, n bigint)
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v_by text := p_by;
    v_rep uuid := p_rep;
    v_market text := p_market;
begin
    if p_studio is distinct from app.sales_studio_id() then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if split_part(p_by, ':', 1) not in ('rep', 'list', 'segment', 'country', 'week')
       or (p_by like '%:%' and p_by not like '%:market') then
        raise exception 'bad cut' using errcode = '22023';
    end if;
    if not (app.sales_has_cap('sales.numbers') or app.sales_sees_all()) then
        if app.current_user_id() is null or not app.sales_has_cap('sales.use') then
            raise exception 'sales_not_found' using errcode = '42501';
        end if;
        v_by := 'week';
        v_rep := app.current_user_id();
        v_market := null;
    end if;
    return query
    with keyed as (
        select case split_part(v_by, ':', 1)
                   when 'rep' then t.rep_id::text
                   when 'list' then coalesce(p.list_id::text, '')
                   when 'segment' then coalesce(cs.segment, '')
                   when 'country' then coalesce(p.country::text, co.country::text, '')
                   else date_trunc('week', (m.at at time zone 'Asia/Kolkata'))::date::text
               end as gk,
               case when v_by like '%:market' then p.market else '' end as km,
               t.rep_id, m.gmail_message_id
        from app.sales_email_messages m
        join app.sales_email_threads t on t.id = m.thread_id
        join app.sales_people p on p.id = t.person_id
        left join app.companies co on co.id = p.company_id
        left join app.company_sales cs on cs.company_id = p.company_id
        where m.studio_id = p_studio and m.direction = 'out' and not m.reminder
          and m.at >= p_from::timestamp at time zone 'Asia/Kolkata'
          and m.at <  (p_to + 1)::timestamp at time zone 'Asia/Kolkata'
          and (v_rep is null or t.rep_id = v_rep)
          and (v_market is null or p.market = v_market)
    ),
    grouped as (
        select x.gk, x.km, count(distinct (x.rep_id, x.gmail_message_id)) as cnt
        from keyed x group by x.gk, x.km
    )
    select case when v_by like '%:market' then g.gk || '|' || g.km else g.gk end,
           case split_part(v_by, ':', 1)
               when 'rep' then coalesce((select u.display_name from app.users u where u.id = g.gk::uuid), 'Nobody')
               when 'list' then coalesce((select l.name from app.sales_lists l where l.id = nullif(g.gk, '')::uuid), 'No list')
               else case when g.gk = '' then 'Unknown' else g.gk end
           end,
           g.cnt
    from grouped g;
end
$$;
revoke all on function app.sales_email_counts(uuid, date, date, text, uuid, text) from public;
grant execute on function app.sales_email_counts(uuid, date, date, text, uuid, text) to xp_app;
