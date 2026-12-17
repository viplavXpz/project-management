-- Email templates carry files (owner, 17 Dec 2026): "email templates have attachments, and Send
-- brochure will be an email template we can send with a PDF".
--
-- * app.sales_email_template_files: the files of a template, in the order they were added. Read
--   by every sales user (a rep sends them), written by holders of sales.settings, exactly as the
--   templates themselves.
-- * A template's file is a sales attachment of its own kind, `template_file`, with no person.
--   Every sales user reads it (the rep's send reads its bytes), as the brochure file always was;
--   every holder of sales.settings may delete it.
--
-- Expand-only: `sales_email_templates.attachment_id` (the one brochure file), `.link` and `.kind`
-- stay, unused from this release on; a later clean-up release drops them (0119 moves what they
-- held into the new shape).

alter table app.sales_attachments drop constraint sales_attachments_kind_check;
alter table app.sales_attachments add constraint sales_attachments_kind_check
    check (kind in ('recording', 'brochure', 'whatsapp_media', 'email_attachment', 'template_file'));

create policy app_template_files on app.sales_attachments as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and kind = 'template_file'
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
-- A holder of sales.settings removes a template's file whoever added it (a file added by another
-- holder was otherwise hidden from the delete, and left behind). The brochure PDF uploaded before
-- 0119 is a template's file too.
create policy app_template_files_delete on app.sales_attachments as permissive for delete to xp_app
    using (studio_id = (select app.sales_studio_id())
           and (kind = 'template_file' or (kind = 'brochure' and person_id is null))
           and (select app.sales_has_cap('sales.settings')));

-- The composite key the files table points at (one studio's template, one studio's file).
alter table app.sales_email_templates
    add constraint sales_email_templates_id_studio_key unique (id, studio_id);

create table app.sales_email_template_files (
    template_id   uuid not null,
    attachment_id uuid not null,
    studio_id     uuid not null references app.studios (id),
    created_at    timestamptz not null default now(),
    primary key (template_id, attachment_id),
    foreign key (template_id, studio_id)
        references app.sales_email_templates (id, studio_id) on delete cascade,
    foreign key (attachment_id, studio_id)
        references app.sales_attachments (id, studio_id) on delete cascade
);
create index sales_email_template_files_attachment_idx
    on app.sales_email_template_files (attachment_id);

alter table app.sales_email_template_files enable row level security;
alter table app.sales_email_template_files force row level security;
create policy owner_all on app.sales_email_template_files as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_select on app.sales_email_template_files as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_email_template_files as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and (select app.sales_has_cap('sales.settings')))
    with check (studio_id = (select app.sales_studio_id())
                and (select app.sales_has_cap('sales.settings')));
grant select, insert, update, delete on app.sales_email_template_files to xp_app;
