-- Grants of 0100's functions (review of the lead page, minor 6, 17 Dec 2026).
--
-- * app.milestones_in_date_order(uuid) has no permission check of its own: it runs only from the
--   date-order trigger (app.keep_date_order, security definer, as the owner). xp_app may not call
--   it, or any statement could reorder any project's milestones.
-- * The freelancer helpers are revoked from PUBLIC by name, as every security definer function
--   is (0030's default privilege is the backstop, not the rule), and stay granted to xp_app: the
--   policies of 0100/0103 and the API's own-job check (`routes::versions::own_job`) call them.

revoke execute on function app.milestones_in_date_order(uuid) from xp_app;

revoke all on function app.current_user_works_on_milestone(uuid) from public;
grant execute on function app.current_user_works_on_milestone(uuid) to xp_app;
revoke all on function app.current_user_works_on_version(uuid) from public;
grant execute on function app.current_user_works_on_version(uuid) to xp_app;
