-- FX8 (SEC-5, DATA-3, DATA-4): an erasure also scrubs the person's name, email and phone from
-- what the notification system kept about OTHER people (outbox data, in-app notices, queued or
-- batched message payloads) and from the forwarded WhatsApp reply; and app.privacy_reapply()
-- replays all of it after a restore.
--
-- The scrub works on regular expressions built from the person's values (name, email, phone
-- with optional separators between digits). Names shorter than 3 characters are never used
-- as a pattern (they would mangle other text).

-- `p` with every match of each pattern (case-insensitive) replaced by the paired replacement.
create function app.privacy_scrub_text(p text, p_pats text[], p_repls text[]) returns text
language plpgsql immutable
set search_path = app, pg_temp
as $$
declare
    v_out text := p;
    i integer;
begin
    if p is null then
        return null;
    end if;
    for i in 1 .. coalesce(cardinality(p_pats), 0) loop
        v_out := regexp_replace(v_out, p_pats[i], p_repls[i], 'gi');
    end loop;
    return v_out;
end
$$;

-- The same over every string value of a JSON document, at any depth (keys are kept).
create function app.privacy_scrub_text_json(p jsonb, p_pats text[], p_repls text[]) returns jsonb
language plpgsql immutable
set search_path = app, pg_temp
as $$
declare
    v_key text;
    v_val jsonb;
    v_out jsonb;
begin
    if p is null then
        return null;
    elsif jsonb_typeof(p) = 'string' then
        return to_jsonb(app.privacy_scrub_text(p #>> '{}', p_pats, p_repls));
    elsif jsonb_typeof(p) = 'object' then
        v_out := '{}'::jsonb;
        for v_key, v_val in select key, value from jsonb_each(p) loop
            v_out := v_out || jsonb_build_object(v_key,
                                                 app.privacy_scrub_text_json(v_val, p_pats, p_repls));
        end loop;
        return v_out;
    elsif jsonb_typeof(p) = 'array' then
        select coalesce(jsonb_agg(app.privacy_scrub_text_json(e, p_pats, p_repls) order by n),
                        '[]'::jsonb)
        into v_out
        from jsonb_array_elements(p) with ordinality as a(e, n);
        return v_out;
    end if;
    return p;
end
$$;

-- A literal, as a regular expression.
create function app.privacy_rx_literal(p text) returns text
language sql immutable
set search_path = app, pg_temp
as $$ select regexp_replace(p, '([^[:alnum:][:space:]])', '\\\1', 'g') $$;

-- The data side of forgetting a person in the notification system, idempotent, no caller
-- check (the checked entry point is app.notify_forget_person; app.privacy_reapply calls this
-- one). Must run while the person's name, email and phone are still readable.
create function app.notify_forget_core(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_name   text;
    v_email  text;
    v_phone  text;
    v_digits text;
    v_out    timestamptz;
    v_pats   text[] := '{}';
    v_repls  text[] := '{}';
    v_anon   text;
    v_side   text;
    v_removed text := app.privacy_redaction_text(p_at);
    v_inbound uuid[] := '{}';
begin
    select u.studio_id, u.display_name, u.email::text, u.phone, u.side
    into v_studio, v_name, v_email, v_phone, v_side
    from app.users u where u.id = p_user;
    if not found then
        return;
    end if;
    v_anon := case when v_side = 'client' then 'Former client member' else 'Former studio member' end;
    select f.whatsapp_opted_out_at into v_out from app.notify_profiles f where f.user_id = p_user;
    if v_phone is not null and v_out is not null then
        insert into app.notify_whatsapp_tombstones (studio_id, phone_sha256, at)
        values (v_studio, app.notify_phone_hash(v_phone), p_at)
        on conflict do nothing;
    end if;

    -- Patterns for what must not stay in other people's rows.
    if v_name is not null and char_length(v_name) >= 3 and v_name is distinct from v_anon then
        v_pats := array_append(v_pats, app.privacy_rx_literal(v_name));
        v_repls := array_append(v_repls, v_anon);
    end if;
    if v_email is not null and char_length(v_email) >= 3 then
        v_pats := array_append(v_pats, app.privacy_rx_literal(v_email));
        v_repls := array_append(v_repls, '[erased]'::text);
    end if;
    if v_phone is not null then
        v_digits := regexp_replace(v_phone, '\D', '', 'g');
        if char_length(v_digits) >= 7 then
            -- +, then the digits with an optional space or dash after each (so "+91 98123 45678"
            -- and "+919812345678" both match).
            v_pats := array_append(v_pats, '\+?' || regexp_replace(v_digits, '(\d)', '\1[ -]?', 'g'));
            v_repls := array_append(v_repls, '[erased]'::text);
        end if;
    end if;

    -- The person's inbound WhatsApp replies and everything forwarded from them.
    if v_phone is not null then
        select coalesce(array_agg(o.id), '{}') into v_inbound
        from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'inbound' and o.data ->> 'from' = v_phone;
        if cardinality(v_inbound) > 0 then
            -- The forwarded text lives in the notices (body) and the composed sends.
            update app.notifications n
            set title = app.privacy_scrub_text(n.title, v_pats, v_repls),
                body = v_removed
            where n.outbox_id = any(v_inbound) and n.body is distinct from v_removed;
            update app.notify_sends s
            set status = 'cancelled', cancel_reason = 'privacy', payload = null,
                updated_at = now(), final_at = coalesce(s.final_at, p_at)
            where s.outbox_id = any(v_inbound) and s.status in ('held', 'queued');
            update app.notify_sends s
            set payload = null
            where s.outbox_id = any(v_inbound) and s.status <> 'sending' and s.payload is not null;
            delete from app.notify_outbox o where o.id = any(v_inbound);
        end if;
    end if;

    -- Their own notification rows go.
    delete from app.notify_sends s where s.user_id = p_user;
    delete from app.notifications n where n.user_id = p_user;
    delete from app.notify_prefs p where p.user_id = p_user;
    delete from app.notify_profiles f where f.user_id = p_user;
    -- whatsapp_consent is append-only (the consent record) and holds no contact value.

    -- Other people's rows that mention them.
    if cardinality(v_pats) > 0 then
        update app.notify_outbox o
        set data = app.privacy_scrub_text_json(o.data, v_pats, v_repls)
        where o.studio_id = v_studio and o.data::text ~* any(v_pats);
        update app.notifications n
        set title = app.privacy_scrub_text(n.title, v_pats, v_repls),
            body = app.privacy_scrub_text(n.body, v_pats, v_repls)
        where n.studio_id = v_studio
          and (n.title ~* any(v_pats) or n.body ~* any(v_pats));
        update app.notify_sends s
        set payload = app.privacy_scrub_text_json(s.payload, v_pats, v_repls),
            batch_items = app.privacy_scrub_text_json(s.batch_items, v_pats, v_repls)
        where s.studio_id = v_studio
          and (s.payload::text ~* any(v_pats) or s.batch_items::text ~* any(v_pats));
    end if;
end
$$;

-- The checked entry point (same checks as before), now a wrapper around the core.
create or replace function app.notify_forget_person(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'erasure needs users.manage' using errcode = '42501';
    end if;
    if p_user = app.current_user_id() then
        raise exception 'cannot erase oneself' using errcode = '42501';
    end if;
    if not exists (select 1 from app.users u where u.id = p_user and u.studio_id = v_studio) then
        raise exception 'no such person' using errcode = '42501';
    end if;
    perform app.notify_forget_core(p_user, p_at);
end
$$;

-- Replay: the notification side first (it reads the person's values, which a restore brought
-- back), then the data side of the erasure.
create or replace function app.privacy_reapply() returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_req record;
    v_record uuid;
    v_count integer := 0;
begin
    for v_req in
        select * from app.privacy_requests where kind in ('erasure', 'note_redaction')
        order by at, id
    loop
        if v_req.kind = 'erasure' then
            perform app.notify_forget_core(v_req.subject_user, v_req.at);
            perform app.privacy_erase_core(v_req.subject_user, v_req.at);
        end if;
        foreach v_record in array v_req.record_ids loop
            perform app.privacy_redact_core(v_record, v_req.at);
        end loop;
        v_count := v_count + 1;
    end loop;
    return v_count;
end
$$;

revoke all on function app.privacy_scrub_text(text, text[], text[]) from public;
revoke all on function app.privacy_scrub_text_json(jsonb, text[], text[]) from public;
revoke all on function app.privacy_rx_literal(text) from public;
revoke all on function app.notify_forget_core(uuid, timestamptz) from public;
