-- Test phase of the UX review (16 Dec 2026). The 12.1 policies of 0100 call their per-row
-- function inside a sub-select, as every policy of the app does (the rule the RLS tests check:
-- `policies_wrap_function_calls_in_subselects`). The rules themselves do not change.

alter policy freelancer_own_jobs on app.versions
    with check (not (select app.current_user_is_freelancer())
                or (select app.current_user_works_on_milestone(milestone_id)));

alter policy freelancer_own_jobs_insert on app.version_items
    with check (not (select app.current_user_is_freelancer())
                or (select app.current_user_works_on_version(version_id)));
alter policy freelancer_own_jobs_update on app.version_items
    using (not (select app.current_user_is_freelancer())
           or (select app.current_user_works_on_version(version_id)))
    with check (not (select app.current_user_is_freelancer())
                or (select app.current_user_works_on_version(version_id)));
alter policy freelancer_own_jobs_delete on app.version_items
    using (not (select app.current_user_is_freelancer())
           or (select app.current_user_works_on_version(version_id)));
