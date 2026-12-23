-- The client's email (owner's decisions, 23 Dec 2026, plan "sales rules" D).
--
-- 1. "Missing" means no email or an email that bounced; an opted-out email counts as present.
--    One SQL predicate, `app.sales_email_missing`, the twin of `domain::sales::email::missing`.
-- 2. "Client won't share an email": a rep stops the reminder for one lead
--    (`sales_people.email_wont_share_at`, with its timeline entry). Adding an email clears it.
--
-- Expand-only: the release before reads none of this; a new nullable column and a new function.

alter table app.sales_people add column email_wont_share_at timestamptz null;

comment on column app.sales_people.email_wont_share_at is
    'When a rep said the client will not share an email (stops the email reminder); null when not said, or when an email was added since.';

create function app.sales_email_missing(p_email public.citext, p_bounced boolean) returns boolean
language sql immutable parallel safe
as $$
    select coalesce(p_bounced, false) or coalesce(btrim(p_email::text), '') = ''
$$;

grant execute on function app.sales_email_missing(public.citext, boolean) to xp_app;
