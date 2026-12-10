-- Sales follow-ups (Dec 2026): retry and reshuffle, a closer after the meeting.
--
-- reshuffled_at: when the person last moved by themselves to another rep because their tries
-- ran out (once only: a person with it set is parked the next time, as before).
-- sdr_id: the rep who had the lead before it went to the closer (who booked the meeting), so
-- the person page and the People list still show them. Ownership is the closer's.
alter table app.sales_people
    add column reshuffled_at timestamptz null,
    add column sdr_id        uuid null,
    add foreign key (sdr_id, studio_id) references app.users (id, studio_id);

-- An audit entry written by the sales system context (a background job, no user): the audit
-- policy reads the studio from the user, so the system cannot insert through it. Only `sales.*`
-- actions, only in the system context, always in the system context's own studio, never with
-- an actor.
create function app.sales_system_audit(
    p_action text, p_target_type text, p_target_id uuid, p_data jsonb, p_at timestamptz
) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_system_studio();
begin
    if app.current_user_id() is not null or v_studio is null then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if p_action not like 'sales.%' then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
    values (v_studio, null, p_action, p_target_type, p_target_id, coalesce(p_data, '{}'::jsonb), p_at);
end
$$;
revoke all on function app.sales_system_audit(text, text, uuid, jsonb, timestamptz) from public;
grant execute on function app.sales_system_audit(text, text, uuid, jsonb, timestamptz) to xp_app;
