-- CRM feedback, 14 Dec: "Call from my phone" gets one key per press. The same key saved again is
-- the same call (a double click, a retry after a reload); a new press is a new call. Replaces
-- the 60-second "same result for the same lead" rule, which refused a real second call.
alter table app.sales_calls add column client_key uuid null;
create unique index sales_calls_client_key_uq on app.sales_calls (rep_id, client_key)
    where client_key is not null;
