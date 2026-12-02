-- FX8 (SEC-5, DATA-3, DATA-4): an erasure also scrubs the person's name, email and phone from
-- what the notification system kept about OTHER people (outbox data, in-app notices, queued or
-- batched message payloads) and from the forwarded WhatsApp reply; and app.privacy_reapply()
-- replays all of it after a restore.
--
-- What is replaced (XSEC-4): the person's own values and nothing that only contains their
-- letters.
--  * Email and phone, as whole tokens, in any text of the studio (they belong to one person).
--  * The name, as a whole word, only in rows linked to the person (their projects, what they did
--    or what is about them); never inside a URL, an email address, a longer name of somebody
--    else, or the name of a project, company or milestone.
--  * Only text: ids, kinds, keys, templates, targets and links keep their values.
--  * Both as typed and as the HTML of an email spells it (domain::notify::wording::escape_html).

-- A literal, as a regular expression. Letters outside ASCII stay as they are; white space
-- matches any white space.
create function app.privacy_rx_literal(p text) returns text
language sql immutable
set search_path = app, pg_temp
as $$
    select regexp_replace(
        regexp_replace(p, '([][\\.*+?^$(){}|/&<>"''#~!@%=:;,`-])', '\\\1', 'g'),
        '\s+', '\\s+', 'g')
$$;

-- As domain::notify::wording::escape_html writes it.
create function app.privacy_html(p text) returns text
language sql immutable
set search_path = app, pg_temp
as $$
    select replace(replace(replace(replace(replace(
        p, '&', '&amp;'), '<', '&lt;'), '>', '&gt;'), '"', '&quot;'), '''', '&#39;')
$$;

-- The characters a word is made of, for a bracket expression: ASCII letters, digits, "_" and
-- "-", and the letters and marks of every other script (not their punctuation), whatever the
-- database's locale says.
create function app.privacy_word_chars() returns text
language sql immutable
set search_path = app, pg_temp
as $$
    select '0-9A-Za-z_' || chr(192) || '-' || chr(2403) || chr(2406) || '-' || chr(8191)
           || chr(11264) || '-' || chr(11775) || chr(12352) || '-' || chr(55295)
           || chr(63744) || '-' || chr(64255) || '-'
$$;

-- What to replace for one person (app.privacy_rules builds it): `contacts` are patterns,
-- replaced by "[erased]"; `names` are patterns, replaced by `anon`; `keep` are longer names that
-- contain the name; a text that does not match `probe` holds none of it.
create type app.privacy_rules_t as (
    contacts text[], names text[], name_flags text, keep text[], anon text, probe text);

create function app.privacy_rules(p_user uuid) returns app.privacy_rules_t
language plpgsql stable
set search_path = app, pg_temp
as $$
declare
    r app.privacy_rules_t;
    v_studio uuid;
    v_name text;
    v_email text;
    v_phone text;
    v_side text;
    v_digits text;
    v_sep constant text := '[ .()' || chr(160) || '-]{0,2}';
    v_w constant text := app.privacy_word_chars();
    v_probes text[] := '{}';
    v_run text;
    v_form text;
begin
    select u.studio_id, btrim(u.display_name), u.email::text, u.phone, u.side
    into v_studio, v_name, v_email, v_phone, v_side
    from app.users u where u.id = p_user;
    r.contacts := '{}';
    r.names := '{}';
    r.keep := '{}';
    r.anon := case when v_side = 'client' then 'Former client member' else 'Former studio member' end;

    if v_email is not null then
        foreach v_form in array array[v_email, app.privacy_html(v_email)] loop
            r.contacts := r.contacts
                || ('(?<![0-9A-Za-z._%+''@-])' || app.privacy_rx_literal(v_form)
                    || '(?![0-9A-Za-z_@-]|\.[0-9A-Za-z])');
        end loop;
        v_probes := v_probes || app.privacy_rx_literal(split_part(v_email, '@', 2));
    end if;
    v_digits := regexp_replace(coalesce(v_phone, ''), '\D', '', 'g');
    if char_length(v_digits) >= 7 then
        -- With or without its "+" and spacing; an Indian number also without its country code.
        r.contacts := r.contacts
            || ('(?<![0-9A-Za-z_])'
                || case when v_digits ~ '^91\d{10}$'
                        then '(?:\+?9' || v_sep || '1' || v_sep || '|0)?'
                             || regexp_replace(substr(v_digits, 3), '(\d)(?=\d)', '\1' || v_sep, 'g')
                        else '\+?' || regexp_replace(v_digits, '(\d)(?=\d)', '\1' || v_sep, 'g') end
                || '(?![0-9A-Za-z_])');
        v_probes := v_probes || regexp_replace(right(v_digits, 7), '(\d)(?=\d)', '\1' || v_sep, 'g');
    end if;

    if v_name is not null and v_name <> r.anon then
        -- A one-word name may be an ordinary word in lower case ("dev"): as written only.
        r.name_flags := case when v_name ~ '\s' then 'gi' else 'g' end;
        foreach v_form in array array[v_name, app.privacy_html(v_name)] loop
            r.names := r.names
                || ('(?<![' || v_w || '])(?<![' || v_w || '][''' || chr(8217) || '])'
                    || '(?<![' || v_w || ']&#39;)' || app.privacy_rx_literal(v_form)
                    || '(?![' || v_w || '])');
        end loop;
        select coalesce(array_agg(distinct f), '{}') into r.keep
        from (select u.display_name as n from app.users u
              where u.studio_id = v_studio and u.id <> p_user
              union select p.name from app.projects p where p.studio_id = v_studio
              union select c.name from app.client_companies c where c.studio_id = v_studio
              union select m.name from app.milestones m where m.studio_id = v_studio) k
        cross join lateral (values (k.n), (app.privacy_html(k.n))) as forms (f)
        where char_length(k.n) > char_length(v_name)
          and strpos(lower(k.n), lower(v_name)) > 0;
        -- The longest plain run of the name: cheap to look for in the stored JSON, however the
        -- rest of the name is escaped there. A name without one is looked for everywhere.
        select m[1] into v_run
        from regexp_matches(v_name, '[0-9A-Za-z]+', 'g') m
        order by char_length(m[1]) desc limit 1;
        v_probes := v_probes || coalesce(v_run, '');
    end if;
    r.probe := case when cardinality(v_probes) = 0 then null
                    when '' = any(v_probes) then '.'
                    else '(' || array_to_string(v_probes, '|') || ')' end;
    return r;
end
$$;

-- `p` without the person: contacts always, the name when `p_names` says the row is linked.
create function app.privacy_scrub_text(p text, r app.privacy_rules_t, p_names boolean) returns text
language plpgsql immutable
set search_path = app, pg_temp
as $$
declare
    v_out text := p;
    v_rx text;
    v_hidden text[];
    i integer;
begin
    if p is null or r.probe is null or p !~* r.probe then
        return p;
    end if;
    foreach v_rx in array r.contacts loop
        v_out := regexp_replace(v_out, v_rx, '[erased]', 'gi');
    end loop;
    if not p_names or cardinality(r.names) = 0 then
        return v_out;
    end if;
    -- Links, email addresses and longer names are set aside while the name is replaced.
    select coalesce(array_agg(x.s order by char_length(x.s) desc, x.s), '{}') into v_hidden
    from (
        select m[1] as s
        from regexp_matches(v_out,
            '([A-Za-z][A-Za-z0-9+.-]*://[^\s<>"'']+|[^\s<>"''@(),;:]+@[^\s<>"''(),;:]+)', 'g') m
        union
        select k from unnest(r.keep) k where strpos(v_out, k) > 0
    ) x;
    for i in 1 .. cardinality(v_hidden) loop
        v_out := replace(v_out, v_hidden[i], chr(57344) || i || chr(57345));
    end loop;
    foreach v_rx in array r.names loop
        v_out := regexp_replace(v_out, v_rx, r.anon, r.name_flags);
    end loop;
    for i in reverse cardinality(v_hidden) .. 1 loop
        v_out := replace(v_out, chr(57344) || i || chr(57345), v_hidden[i]);
    end loop;
    return v_out;
end
$$;

-- The same over the text of a JSON document, at any depth. Technical values (ids, kinds, keys,
-- links) are kept.
create function app.privacy_scrub_text_json(p jsonb, r app.privacy_rules_t, p_names boolean)
returns jsonb
language plpgsql immutable
set search_path = app, pg_temp
as $$
declare
    v_out jsonb;
begin
    if jsonb_typeof(p) = 'string' then
        return to_jsonb(app.privacy_scrub_text(p #>> '{}', r, p_names));
    elsif jsonb_typeof(p) = 'object' then
        select coalesce(jsonb_object_agg(e.key, case
                   when e.key ~ '(^|_)(id|ids|kind|key|keys|token|hash|url|target|template|action|event|status|channel|side|source|purpose)$'
                   then e.value
                   else app.privacy_scrub_text_json(e.value, r, p_names) end), '{}'::jsonb)
        into v_out from jsonb_each(p) e;
        return v_out;
    elsif jsonb_typeof(p) = 'array' then
        select coalesce(jsonb_agg(app.privacy_scrub_text_json(a.e, r, p_names) order by a.n),
                        '[]'::jsonb)
        into v_out
        from jsonb_array_elements(p) with ordinality as a(e, n);
        return v_out;
    end if;
    return p;
end
$$;

-- `p` cut to a column's limit: a replacement may be longer than what it replaces.
create function app.privacy_clip(p text, p_max integer) returns text
language sql immutable
set search_path = app, pg_temp
as $$
    select case when char_length(p) > p_max then left(p, p_max - 1) || chr(8230) else p end
$$;

-- The projects `p_user` has to do with: member (any status), assigned, contact, or someone who
-- did or recorded something there (assignments a deactivation just ended are in its audit row).
create function app.privacy_projects_of(p_user uuid) returns uuid[]
language sql stable
set search_path = app, pg_temp
as $$
    select coalesce(array_agg(distinct x.project), '{}') from (
        select pm.project_id as project from app.project_members pm where pm.user_id = p_user
        union select a.project_id from app.milestone_assignees a where a.user_id = p_user
        union select t.project_id from app.tasks t where t.assignee_user_id = p_user
        union select c.project_id from app.comment_assignments c where c.assignee_id = p_user
        union select c.project_id from app.comments c where p_user in (c.author_id, c.logged_by)
        union select p.id from app.projects p where p.contact_user_id = p_user
        union select h.project_id from app.project_history h where h.actor_id = p_user
        union select o.project_id from app.on_behalf_records o where o.recorded_by = p_user
        union select p.id from app.audit_events e
              join app.projects p on p.studio_id = e.studio_id
                   and p.id in (app.notify_try_uuid(e.data ->> 'project'),
                                app.notify_try_uuid(e.data ->> 'project_id'),
                                case when e.target_type = 'project' then e.target_id end)
              where e.actor_user_id = p_user or e.target_id = p_user
                 or e.data ->> 'user' = p_user::text
        union select m.project_id from app.audit_events e
              join app.milestones m on m.studio_id = e.studio_id
                   and e.data -> 'milestones' ? m.id::text
              where e.action = 'user.assignments_removed' and e.target_id = p_user
        union select t.project_id from app.audit_events e
              join app.tasks t on t.studio_id = e.studio_id and e.data -> 'tasks' ? t.id::text
              where e.action = 'user.assignments_removed' and e.target_id = p_user
    ) x where x.project is not null
$$;

-- The data side of forgetting a person in the notification system, idempotent, no caller
-- check (the checked entry point is app.notify_forget_person; app.privacy_reapply calls this
-- one). Must run while the person's name, email and phone are still readable.
create function app.notify_forget_core(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_phone  text;
    v_out    timestamptz;
    v_rules  app.privacy_rules_t;
    v_projects uuid[];
    v_linked uuid[];
    v_removed text := app.privacy_redaction_text(p_at);
    v_inbound uuid[] := '{}';
begin
    select u.studio_id, u.phone into v_studio, v_phone
    from app.users u where u.id = p_user;
    if not found then
        return;
    end if;
    select f.whatsapp_opted_out_at into v_out from app.notify_profiles f where f.user_id = p_user;
    if v_phone is not null and v_out is not null then
        insert into app.notify_whatsapp_tombstones (studio_id, phone_sha256, at)
        values (v_studio, app.notify_phone_hash(v_phone), p_at)
        on conflict do nothing;
    end if;

    v_rules := app.privacy_rules(p_user);
    v_projects := app.privacy_projects_of(p_user);

    -- The person's inbound WhatsApp replies and everything forwarded from them.
    if v_phone is not null then
        select coalesce(array_agg(o.id), '{}') into v_inbound
        from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'inbound' and o.data ->> 'from' = v_phone;
        if cardinality(v_inbound) > 0 then
            -- The forwarded text lives in the notices (body) and the composed sends.
            update app.notifications n
            set title = app.privacy_clip(app.privacy_scrub_text(n.title, v_rules, true), 500),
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
    if v_rules.probe is null then
        return;
    end if;
    -- Outbox rows linked to the person: their projects, their own actions, about them, or
    -- linked to nothing at all.
    select coalesce(array_agg(o.id), '{}') into v_linked
    from app.notify_outbox o
    where o.studio_id = v_studio
      and (o.project_id = any(v_projects) or o.actor_id = p_user or o.subject_id = p_user
           or strpos(o.data::text, p_user::text) > 0
           or (o.project_id is null and o.actor_id is null and o.subject_id is null
               and not o.data ? 'person_id'));
    update app.notify_outbox o
    set data = x.data
    from (select q.id, app.privacy_scrub_text_json(q.data, v_rules, q.id = any(v_linked)) as data
          from app.notify_outbox q
          where q.studio_id = v_studio and q.data::text ~* v_rules.probe) x
    where o.id = x.id and o.data is distinct from x.data;
    -- Notices and sends: linked through their outbox row or project; one whose outbox row is
    -- already purged and that names no project may be about anybody.
    update app.notifications n
    set title = x.title, body = x.body
    from (select q.id,
                 app.privacy_clip(app.privacy_scrub_text(q.title, v_rules, l.linked), 500) as title,
                 app.privacy_clip(app.privacy_scrub_text(q.body, v_rules, l.linked), 4000) as body
          from app.notifications q
          cross join lateral (select
              coalesce(q.project_id = any(v_projects), false)
              or coalesce(q.outbox_id = any(v_linked), false)
              or (q.project_id is null and q.outbox_id is null) as linked) l
          where q.studio_id = v_studio
            and (q.title ~* v_rules.probe or q.body ~* v_rules.probe)) x
    where n.id = x.id and (n.title, n.body) is distinct from (x.title, x.body);
    update app.notify_sends s
    set payload = x.payload, batch_items = x.batch_items
    from (select q.id,
                 app.privacy_scrub_text_json(q.payload, v_rules, l.linked) as payload,
                 app.privacy_scrub_text_json(q.batch_items, v_rules, l.linked) as batch_items
          from app.notify_sends q
          cross join lateral (select
              coalesce(q.project_id = any(v_projects), false)
              or coalesce(q.outbox_id = any(v_linked), false)
              or (q.project_id is null and q.outbox_id is null) as linked) l
          where q.studio_id = v_studio
            and (q.payload::text ~* v_rules.probe or q.batch_items::text ~* v_rules.probe)) x
    where s.id = x.id
      and (s.payload, s.batch_items) is distinct from (x.payload, x.batch_items);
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

revoke all on function app.privacy_rx_literal(text) from public;
revoke all on function app.privacy_html(text) from public;
revoke all on function app.privacy_word_chars() from public;
revoke all on function app.privacy_rules(uuid) from public;
revoke all on function app.privacy_scrub_text(text, app.privacy_rules_t, boolean) from public;
revoke all on function app.privacy_scrub_text_json(jsonb, app.privacy_rules_t, boolean) from public;
revoke all on function app.privacy_clip(text, integer) from public;
revoke all on function app.privacy_projects_of(uuid) from public;
revoke all on function app.notify_forget_core(uuid, timestamptz) from public;
