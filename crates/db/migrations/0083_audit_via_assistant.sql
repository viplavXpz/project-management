-- AI helper, Task 3.2 (design 5.3): a confirmed card's lines run through the real routes, and
-- every audit entry they write is marked "via the helper".
--
-- `audit_events.via_assistant`: true for an entry written while the helper applied a card line.
-- No writer names the column: its default reads the transaction setting `app.via_assistant`,
-- which `db::tx` sets (beside `app.user_id`) for every transaction of a replayed request. So
-- `db::audit::record`, and the definer functions and triggers that write audit entries
-- themselves, mark their rows alike, and every other transaction leaves it false. Rows written
-- before this migration are false.

alter table app.audit_events
    add column via_assistant boolean not null
    default coalesce(current_setting('app.via_assistant', true) = 'on', false);

-- A card waiting for an answer to one of its lines ("ask first": someone's access ends, a client
-- date is in the way). An answer moves it to `applying` again under the row lock, as Confirm
-- does an open card; Cancel ends it.
alter table app.assistant_cards drop constraint assistant_cards_state_check;
alter table app.assistant_cards add constraint assistant_cards_state_check
    check (state in ('open', 'applying', 'asked', 'done', 'cancelled'));
