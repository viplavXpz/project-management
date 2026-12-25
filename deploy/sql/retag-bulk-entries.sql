-- Run by deploy/release.sh after the new api serves. The same UPDATE as part 1 of migration
-- 0144_audit_r2_sales_rules.sql, once more: a bulk status change made by the release before,
-- between the migration and the new api, wrote entries without `bulk` and `no_call`, which would
-- count as calls for good. Idempotent. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints how many entries it tagged.
set role xp_migrator;
set lock_timeout = '3s';
with tagged as (
    update app.sales_timeline t
       set data = t.data || '{"bulk": true, "no_call": true}'::jsonb
      from app.audit_events a
     where a.action = 'sales.bulk_changed'
       and a.data -> 'change' ->> 'kind' = 'status'
       and a.studio_id = t.studio_id
       and a.actor_user_id = t.actor_id
       and a.at = t.at
       and t.kind = 'status'
       and not (t.data ? 'bulk' and t.data ? 'no_call')
    returning 1
)
select count(*) || ' bulk status entries tagged' from tagged;
