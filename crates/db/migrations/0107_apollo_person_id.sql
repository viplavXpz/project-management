-- Apollo's person id beside the contact id (review I-4, 16 Dec 2026).
--
-- An Apollo list is read through its contact search, whose `id` is the contact's own id in the
-- account; the person behind it (what "Find numbers and emails" sends to people/bulk_match as
-- `details[].id`, and what the numbers webhook names) is the contact's `person_id`. Imports kept
-- only the contact id (apollo_id, still how a list imported again finds its people), so Apollo
-- could not find anyone by it and matched on name and company instead: more misses, and a
-- namesake's email could fill an empty one.
--
-- An import now keeps the person id too, and a list imported again fills it for the people it
-- finds. A lead without one is matched by its LinkedIn address alone, or left out.

alter table app.sales_people add column apollo_person_id text null
    check (apollo_person_id is null or length(apollo_person_id) <= 200);
