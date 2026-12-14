-- CRM feedback, 14 Dec: one email template is "for follow-ups". An Email next action that is due
-- opens the composer with it.
alter table app.sales_email_templates
    add column for_follow_ups boolean not null default false;
create unique index sales_email_templates_follow_up_uq on app.sales_email_templates (studio_id)
    where for_follow_ups;
