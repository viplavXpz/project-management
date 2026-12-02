-- Final fixes after the security re-test.
--
-- NEW-3: an invitation to a project that was archived after it was sent is no longer valid. The
-- accept function is a definer, so the 0037 trigger (which only binds the app login) does not
-- see it; the function refuses itself. The invitation stays unconsumed, like an expired one.
-- Only the project grant is affected: invitations without a project (staff accounts) are not.
-- Taken from 0004 (the latest definition) with one added check.
create or replace function app.auth_accept_invitation(p_invitation_id uuid, p_now timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v app.invitations%rowtype;
begin
    select * into v
    from app.invitations i
    where i.id = p_invitation_id
      and i.accepted_at is null
      and i.revoked_at is null
      and i.expires_at > p_now
    for update;
    if not found then
        return false;
    end if;
    if not exists (select 1 from app.users u
                   where u.id = v.user_id and u.status <> 'deactivated') then
        return false;
    end if;
    if v.project_id is not null and app.project_is_archived(v.project_id) then
        return false;
    end if;

    update app.invitations i set accepted_at = p_now where i.id = v.id;
    update app.users u set status = 'active' where u.id = v.user_id and u.status = 'invited';
    if v.project_id is not null then
        insert into app.project_members as pm (project_id, user_id, studio_id, role_id, status)
        values (v.project_id, v.user_id, v.studio_id, v.role_id, 'active')
        on conflict (project_id, user_id)
        do update set status = 'active', role_id = excluded.role_id;
    end if;

    insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id,
                                  data, at)
    values (v.studio_id, v.user_id, 'invitation.accepted', 'invitation', v.id,
            jsonb_build_object('side', v.side, 'role_id', v.role_id,
                               'project_id', v.project_id),
            p_now);
    return true;
end
$$;

-- XSEC-4 leftovers and NEW-1 (erasure speed). From 0038, the latest definitions of both
-- functions, with these changes:
--  * a name matches whatever its letter case (still only as a whole word);
--  * a phone number also matches without its country code (1 to 3 leading digits);
--  * rows that cannot hold the name are skipped by a plain substring test on the name's longest
--    word, before the heavy work of setting links and addresses aside and replacing the name.
alter type app.privacy_rules_t add attribute name_probe text;

create or replace function app.privacy_rules(p_user uuid) returns app.privacy_rules_t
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
    v_alts text[];
    v_cc text;
    k integer;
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
        -- As written with the country code (with or without its "+" and spacing), and in the
        -- national forms: without 1 to 3 leading digits (the country code) and, where it is
        -- written, with a leading 0 ("415-555-0123", "(415) 555-0123", "098123 45678").
        v_alts := array['\+?' || regexp_replace(v_digits, '(\d)(?=\d)', '\1' || v_sep, 'g')];
        for k in 1 .. 3 loop
            exit when char_length(v_digits) - k < 7;
            v_cc := regexp_replace(left(v_digits, k), '(\d)(?=\d)', '\1' || v_sep, 'g');
            v_alts := v_alts
                || ('(?:\+?' || v_cc || v_sep || '|0)?'
                    || regexp_replace(substr(v_digits, k + 1), '(\d)(?=\d)', '\1' || v_sep, 'g'));
        end loop;
        r.contacts := r.contacts
            || ('(?<![0-9A-Za-z_])(?:' || array_to_string(v_alts, '|') || ')(?![0-9A-Za-z_])');
        v_probes := v_probes || regexp_replace(right(v_digits, 7), '(\d)(?=\d)', '\1' || v_sep, 'g');
    end if;

    if v_name is not null and v_name <> r.anon then
        -- Whatever the letter case: "RAM" and "ram" go with "Ram", never "program" (the word
        -- boundaries below).
        r.name_flags := 'gi';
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
        -- A cheap test for rows that cannot hold the name, whatever its script: its longest
        -- word (without the characters HTML writes differently), in lower case.
        select lower(w) into r.name_probe
        from regexp_split_to_table(v_name, '\s+') w
        where w !~ '[&<>"'']'
        order by char_length(w) desc, w limit 1;
        -- The longest plain run of the name: cheap to look for in the stored JSON, however the
        -- rest of the name is escaped there. A name without one is looked for by that word
        -- (a name in another script, say), and only a name with neither everywhere.
        select m[1] into v_run
        from regexp_matches(v_name, '[0-9A-Za-z]+', 'g') m
        order by char_length(m[1]) desc limit 1;
        v_probes := v_probes || coalesce(v_run, app.privacy_rx_literal(r.name_probe), '');
    end if;
    r.probe := case when cardinality(v_probes) = 0 then null
                    when '' = any(v_probes) then '.'
                    else '(' || array_to_string(v_probes, '|') || ')' end;
    return r;
end
$$;

create or replace function app.privacy_scrub_text(p text, r app.privacy_rules_t, p_names boolean) returns text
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
    if not p_names or cardinality(r.names) = 0
       or (r.name_probe is not null and strpos(lower(v_out), r.name_probe) = 0) then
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


-- XSEC-13: the older sign-in overloads are superseded and nothing calls them any more (the Rust
-- code uses the 12-argument verify and the 14-argument send reservation; no other function
-- calls any of these three). Dropping them takes their execute grants to xp_app with them.
drop function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer);
drop function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer, integer, interval);
drop function app.auth_otp_reserve_send(uuid, text, inet, timestamptz, interval, integer, interval, integer);
