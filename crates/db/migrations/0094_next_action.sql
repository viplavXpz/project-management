-- CRM feedback, 14 Dec: the next action rides on the follow-up. What to do (call, email,
-- WhatsApp; none reads as a call) and what we are waiting for, set and cleared with
-- follow_up_on. "Set next action" writes its own history kind.
alter table app.sales_people
    add column follow_up_action text null
        check (follow_up_action in ('call', 'email', 'whatsapp')),
    add column waiting_for text null check (length(waiting_for) <= 200);

alter table app.sales_timeline drop constraint sales_timeline_kind_check;
alter table app.sales_timeline add constraint sales_timeline_kind_check check (kind in
    ('note', 'status', 'owner', 'import', 'meeting', 'whatsapp', 'email', 'call', 'onboarded',
     'change', 'next_action'));
