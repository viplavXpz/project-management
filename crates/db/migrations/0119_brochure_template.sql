-- Send brochure becomes an email template (owner, 17 Dec 2026): "remove Send brochure, there was
-- a confusion; what we want is that email templates have attachments, and Send brochure will be
-- an email template we can send with a PDF".
--
-- What the brochure templates held moves into the shape of 0118, so nothing is lost:
-- 1. Each template's one file (`attachment_id`) becomes its first file.
-- 2. A brochure's link goes under its message (the link setting is gone from the screens).
-- 3. Each studio has an email template named "Brochure": the one already named so, else its
--    brochure template (the one with a file first, then a switched-on one, then the latest
--    changed) renamed, else a new one. The brochure PDF that was uploaded is attached to it.
-- 4. There is one kind of template from now on: every template is an email template.
-- 5. A new studio starts with the "Brochure" template (no file yet).
--
-- Expand-only: `attachment_id`, `link` and `kind` stay as they are, unused; the clean-up
-- release after this one drops them.

-- 1. The one file of each template.
insert into app.sales_email_template_files (template_id, attachment_id, studio_id, created_at)
select t.id, t.attachment_id, t.studio_id, t.updated_at
from app.sales_email_templates t
where t.attachment_id is not null
on conflict do nothing;

-- 2. A link goes under the message (when it is not already in it and there is room).
update app.sales_email_templates
set body = case when btrim(body) = '' then link else body || E'\n\n' || link end
where link is not null
  and btrim(link) <> ''
  and position(link in body) = 0
  and length(body) + length(link) + 2 <= 20000;

-- 3. "Brochure" in every studio, with the uploaded PDF.
do $$
declare
    s record;
    source_id uuid;
    source_file uuid;
    target_id uuid;
begin
    for s in select id from app.studios loop
        select t.id, t.attachment_id into source_id, source_file
        from app.sales_email_templates t
        where t.studio_id = s.id and t.kind = 'brochure'
        order by (t.attachment_id is not null) desc, t.active desc, t.updated_at desc, t.id
        limit 1;

        select t.id into target_id
        from app.sales_email_templates t
        where t.studio_id = s.id and t.name = 'Brochure';

        if target_id is null and source_id is not null then
            update app.sales_email_templates set name = 'Brochure' where id = source_id;
            target_id := source_id;
        elsif target_id is null then
            insert into app.sales_email_templates (studio_id, kind, name, subject, body)
            values (s.id, 'email', 'Brochure', 'Xperienz brochure for {{company}}',
                    E'Hi {{first_name|there}},\n\nAs promised, here is our brochure.\n\nBest regards,\n{{rep_name}}')
            returning id into target_id;
        end if;

        if source_file is not null then
            insert into app.sales_email_template_files (template_id, attachment_id, studio_id)
            values (target_id, source_file, s.id)
            on conflict do nothing;
        end if;

        update app.sales_email_templates
        set subject = 'Xperienz brochure for {{company}}'
        where id = target_id and btrim(subject) = '';
        update app.sales_email_templates
        set body = E'Hi {{first_name|there}},\n\nAs promised, here is our brochure.\n\nBest regards,\n{{rep_name}}'
        where id = target_id and btrim(body) = '';
    end loop;
end
$$;

-- 4. One kind.
update app.sales_email_templates set kind = 'email' where kind = 'brochure';

-- 5. A new studio's template.
create or replace function app.sales_google_seed_studio() returns trigger
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.sales_email_templates (studio_id, kind, name, subject, body)
    values (new.id, 'email', 'Brochure',
            'Xperienz brochure for {{company}}',
            E'Hi {{first_name|there}},\n\nAs promised, here is our brochure.\n\nBest regards,\n{{rep_name}}')
    on conflict (studio_id, name) do nothing;
    return new;
end
$$;
