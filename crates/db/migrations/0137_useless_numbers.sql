-- Useless numbers (the owner, 23 Dec 2026): landlines, toll-free, shared-cost and premium numbers,
-- and every company number (Apollo's work_hq or corporate number, the organisation's switchboard,
-- the import's "Corporate Ph no"), even a mobile, are of no use to sales.
--
-- They stay stored, so the lead is still found by them (imports, Apollo, incoming calls and the
-- duplicate checks read `valid` as before), but they are hidden: never the main number, never
-- called or sent a WhatsApp, not on the lead's list of numbers. The rule needs the phone plan of
-- the `phonenumber` library, so the API decides it as each number is written, and a one-off
-- command (`phones-tidy`) classifies the numbers stored before this release.
--
-- - `usable`: a valid number reps may call. False for a useless number and for one that is not a
--   number (`valid` false). A valid number written by the release before reads true until the
--   command has run.
-- - `kind`: mobile, landline, toll_free, shared_cost, premium, corporate or other; null until
--   classified.
--
-- Expand-only: the release before writes neither column and reads neither.

alter table app.sales_phones
    add column usable boolean not null default true,
    add column kind text null
        check (kind in ('mobile', 'landline', 'toll_free', 'shared_cost', 'premium', 'corporate',
                        'other'));
