-- Who pressed Book (29 Dec). `rep_id` stays the rep whose Google calendar holds the event (the
-- token every move and cancel uses); someone who sees everyone's leads can now book on the lead
-- owner's calendar. Expand only: null for meetings booked before.
alter table app.sales_meetings
    add column if not exists booked_by uuid null;

comment on column app.sales_meetings.booked_by is
    'The user who pressed Book. rep_id is whose Google calendar holds the event.';
