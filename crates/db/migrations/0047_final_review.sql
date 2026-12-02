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

-- Final review S1: the sentence "who is told, how and when" names only channels the client's
-- people have, and knows when it is night for them. Their notification profiles are their own
-- rows, so this narrow definer function answers a studio user who sees the project: for each
-- active client member, whether a message can go by email and by WhatsApp (address, bounce,
-- opt-out, unreachable number, notice seen: as the sender decides it, personal mutes aside), and
-- the time zone their quiet hours run in. No address, no reason.
create function app.client_channels(p_project uuid, p_at timestamptz)
returns table (user_id uuid, email boolean, whatsapp boolean, time_zone text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id,
           u.email is not null
             and not (n.email_suppressed_at is not null
                      and lower(n.email_suppressed_address::text) = lower(u.email::text)),
           u.phone is not null
             and n.whatsapp_informed_at is not null
             and n.whatsapp_opted_out_at is null
             and not (n.whatsapp_unreachable_at is not null
                      and n.whatsapp_unreachable_at > p_at - interval '30 days'
                      and n.whatsapp_unreachable_phone is not distinct from u.phone),
           n.time_zone
    from app.project_members pm
    join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id
    left join app.notify_profiles n on n.user_id = u.id
    where pm.project_id = p_project
      and app.current_side() = 'studio'
      and pm.studio_id = app.current_studio_id()
      and p_project in (select app.visible_project_ids())
      and pm.status = 'active' and u.side = 'client' and u.status = 'active'
$$;
revoke all on function app.client_channels(uuid, timestamptz) from public;
grant execute on function app.client_channels(uuid, timestamptz) to xp_app;
