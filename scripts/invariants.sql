-- DATA invariant checker (FX8 / DATA-9). Run as the superuser (postgres) on a migrated database:
--   psql -X -q -At -F'|' -f scripts/invariants.sql
-- Prints one line per violated invariant: code|count|sample.
-- Permanent users: scripts/check-invariants.sh (CI, after the browser tests; known open findings
-- are listed in scripts/invariants.allow) and the opt-in teardown db::testing::TestDb::assert_invariants.
-- Every check is read-only; the RLS section runs as xp_app inside a rolled-back transaction.
\set ON_ERROR_STOP 1
begin;
set local statement_timeout = '120s';
create temp table inv (code text, detail text) on commit drop;
grant insert on inv to xp_app;

-- ===== Recorded decisions =====================================================================
-- D1 plan confirmed by a studio user without a matching record; D2 by a client user with one.
insert into inv select 'D1 studio plan confirmation without on-behalf record', s.id::text
from app.plan_snapshots s join app.users u on u.id = s.confirmed_by
where u.side = 'studio' and (s.on_behalf_id is null or not exists (
  select 1 from app.on_behalf_records r where r.id = s.on_behalf_id and r.subject_kind = 'plan_confirmation' and r.subject_id = s.id));
insert into inv select 'D2 client plan confirmation carries an on-behalf record', s.id::text
from app.plan_snapshots s join app.users u on u.id = s.confirmed_by where u.side = 'client' and s.on_behalf_id is not null;
insert into inv select 'D1 studio date-change decision without on-behalf record', r.id::text
from app.date_change_requests r join app.users u on u.id = r.decided_by
where r.status in ('approved','declined') and u.side = 'studio' and (r.on_behalf_id is null or not exists (
  select 1 from app.on_behalf_records o where o.id = r.on_behalf_id and o.subject_kind = 'date_change_decision' and o.subject_id = r.id));
insert into inv select 'D2 client date-change decision carries an on-behalf record', r.id::text
from app.date_change_requests r join app.users u on u.id = r.decided_by where r.status in ('approved','declined') and u.side = 'client' and r.on_behalf_id is not null;
insert into inv select 'D3 date change withdrawn by a client or with a record', r.id::text
from app.date_change_requests r left join app.users u on u.id = r.decided_by where r.status = 'withdrawn' and (u.side is distinct from 'studio' or r.on_behalf_id is not null);
insert into inv select 'D1 studio-sent round without on-behalf record', r.id::text
from app.rounds r join app.users u on u.id = r.sent_by where u.side = 'studio' and (r.on_behalf_id is null or not exists (
  select 1 from app.on_behalf_records o where o.id = r.on_behalf_id and o.subject_kind = 'round' and o.subject_id = r.id));
insert into inv select 'D2 client-sent round carries an on-behalf record', r.id::text
from app.rounds r join app.users u on u.id = r.sent_by where u.side = 'client' and r.on_behalf_id is not null;
insert into inv select 'D1 studio approval without on-behalf record', a.id::text
from app.approvals a join app.users u on u.id = a.approved_by where u.side = 'studio' and a.on_behalf_id is null;
insert into inv select 'D2 client approval carries an on-behalf record', a.id::text
from app.approvals a join app.users u on u.id = a.approved_by where u.side = 'client' and a.on_behalf_id is not null;
insert into inv select 'D4 approval record of another subject', a.id::text
from app.approvals a join app.on_behalf_records o on o.id = a.on_behalf_id
where not ((o.subject_kind = 'round' and o.subject_id = a.round_id) or (o.subject_kind = 'approval' and o.subject_id = a.version_id));
insert into inv select 'D4 approval in a round whose record differs', a.id::text
from app.approvals a join app.rounds r on r.id = a.round_id where a.on_behalf_id is distinct from r.on_behalf_id;
insert into inv select 'D1 studio extra-round request without the round''s record', q.id::text
from app.approval_requests q join app.users u on u.id = q.requested_by join app.rounds r on r.id = q.round_id
where u.side = 'studio' and q.on_behalf_id is null;
insert into inv select 'D2 client extra-round request carries an on-behalf record', q.id::text
from app.approval_requests q join app.users u on u.id = q.requested_by where u.side = 'client' and q.on_behalf_id is not null;
insert into inv select 'D5 history actor side differs from the actor''s side', h.id::text || ' ' || h.kind
from app.project_history h join app.users u on u.id = h.actor_id where u.side <> h.actor_side;
insert into inv select 'D5 history row of a recorded decision: recorder differs from actor', h.id::text || ' ' || h.kind
from app.project_history h join app.on_behalf_records o on o.id = h.on_behalf_id where o.recorded_by is distinct from h.actor_id;
insert into inv select 'D6 on-behalf record that nothing links', o.id::text || ' ' || o.subject_kind
from app.on_behalf_records o
where not exists (select 1 from app.plan_snapshots x where x.on_behalf_id = o.id)
  and not exists (select 1 from app.date_change_requests x where x.on_behalf_id = o.id)
  and not exists (select 1 from app.rounds x where x.on_behalf_id = o.id)
  and not exists (select 1 from app.approvals x where x.on_behalf_id = o.id)
  and not exists (select 1 from app.approval_requests x where x.on_behalf_id = o.id)
  and not exists (select 1 from app.project_history x where x.on_behalf_id = o.id);
insert into inv select 'D7 decided client decision without a history row', s.id::text
from app.plan_snapshots s where s.status in ('confirmed') and not exists (
  select 1 from app.project_history h where h.kind = 'plan_confirmed' and h.subject_id = s.id);
insert into inv select 'D7 decided date change without a history row', r.id::text
from app.date_change_requests r where r.status in ('approved','declined') and not exists (
  select 1 from app.project_history h where h.kind in ('date_change_approved','date_change_declined') and h.subject_id = r.id);
insert into inv select 'D8 project confirmed without a confirmed plan', p.id::text
from app.projects p where p.plan_status = 'confirmed' and not exists (
  select 1 from app.plan_snapshots s where s.project_id = p.id and s.status in ('confirmed'));
insert into inv select 'D9 logged client comment by a non-studio logger / sent logged without record', c.id::text
from app.comments c join app.users u on u.id = c.author_id left join app.rounds r on r.id = c.round_id
where c.side = 'client' and u.side = 'studio' and (c.logged_by is null or (c.round_id is not null and r.on_behalf_id is null));

-- ===== Review status ==========================================================================
create temp table rv on commit drop as
with cur as (
  select distinct on (v.milestone_id) v.milestone_id, v.id
  from app.versions v where v.kind = 'review' and v.visibility = 'shared' and v.deleted_at is null
  order by v.milestone_id, v.client_number desc)
select m.id, m.project_id, m.status, m.kind, m.review_reopened_at, m.completed_at, cur.id as cur_version,
  (cur.id is not null and exists (select 1 from app.version_items vi where vi.version_id = cur.id)
   and not exists (select 1 from app.version_items vi where vi.version_id = cur.id
                   and not exists (select 1 from app.approvals a where a.slot_id = vi.slot_id and a.file_id = vi.file_id))) as complete
from app.milestones m left join cur on cur.milestone_id = m.id where m.kind = 'review';
insert into inv select 'R1 review milestone done but its current review is not fully approved', id::text || ' cur=' || coalesce(cur_version::text,'none')
from rv where status = 'done' and not complete;
insert into inv select 'R2 review milestone fully approved but not done', id::text || ' status=' || status
from rv where complete and status <> 'done' and review_reopened_at is null;
insert into inv select 'R3 approval of a (slot,file) that is not an item of its version', a.id::text
from app.approvals a where not exists (select 1 from app.version_items vi where vi.version_id = a.version_id and vi.slot_id = a.slot_id and vi.file_id = a.file_id);
insert into inv select 'R4 round counters disagree with its comments/approvals', r.id::text || ' cc=' || r.comment_count || '/' ||
  (select count(*) from app.comments c where c.round_id = r.id) || ' ac=' || r.approved_count || '/' || (select count(*) from app.approvals a where a.round_id = r.id)
from app.rounds r
where r.comment_count <> (select count(*) from app.comments c where c.round_id = r.id)
   or r.approved_count <> (select count(*) from app.approvals a where a.round_id = r.id);
insert into inv select 'R5 approval on a version never shared', a.id::text
from app.approvals a join app.versions v on v.id = a.version_id where not v.ever_shared;
insert into inv select 'R6 milestone status/completed_at mismatch', m.id::text from app.milestones m where (m.status='done') <> (m.completed_at is not null);

-- ===== Delivery ===============================================================================
insert into inv select 'V1 delivery milestone done without a released final', m.id::text
from app.milestones m where m.kind = 'delivery' and m.status = 'done'
  and not exists (select 1 from app.versions v where v.milestone_id = m.id and v.kind = 'final' and v.released_at is not null and v.deleted_at is null);
insert into inv select 'V2 project delivered without a released final', p.id::text
from app.projects p where p.delivered_at is not null
  and not exists (select 1 from app.versions v where v.project_id = p.id and v.kind = 'final' and v.released_at is not null);
insert into inv select 'V3 released final not on the delivery milestone', v.id::text
from app.versions v join app.milestones m on m.id = v.milestone_id where v.released_at is not null and m.kind <> 'delivery';
insert into inv select 'V4 released final without a finals_released history row', v.id::text
from app.versions v where v.released_at is not null and not exists (
  select 1 from app.project_history h where h.kind = 'finals_released' and h.subject_id = v.id);
insert into inv select 'V5 withdrawn final without a finals_withdrawn history row', v.id::text
from app.versions v where v.withdrawn_at is not null and not exists (
  select 1 from app.project_history h where h.kind = 'finals_withdrawn' and h.subject_id = v.id);
insert into inv select 'V6 shared or released version of an internal milestone', v.id::text
from app.versions v join app.milestones m on m.id = v.milestone_id where m.kind = 'internal' and (v.ever_shared or v.ever_released);
insert into inv select 'V7 released final with an item file that is not ready', v.id::text || ' ' || f.id::text || ' ' || f.status
from app.versions v join app.version_items vi on vi.version_id = v.id join app.files f on f.id = vi.file_id
where v.released_at is not null and (f.status <> 'ready' or f.deleted_at is not null);
insert into inv select 'V8 shared review version with a deleted or not-ready file', v.id::text || ' ' || f.id::text || ' ' || f.status
from app.versions v join app.version_items vi on vi.version_id = v.id join app.files f on f.id = vi.file_id
where v.visibility = 'shared' and v.deleted_at is null and (f.status <> 'ready' or f.deleted_at is not null);

-- ===== Dates ==================================================================================
insert into inv select 'T1 milestone planned_end later than its agreed_date', m.id::text
from app.milestones m where m.agreed_date is not null and m.planned_end > m.agreed_date;
insert into inv select 'T2 task ends after its milestone''s agreed date', t.id::text || ' ' || t.planned_end || '>' || m.agreed_date
from app.tasks t join app.milestones m on m.id = t.milestone_id where m.agreed_date is not null and t.planned_end > m.agreed_date;
insert into inv select 'T3 internal milestone with an agreed date', m.id::text from app.milestones m where m.kind = 'internal' and m.agreed_date is not null;
insert into inv select 'T4 approved move whose milestone agreed date is not the target', r.id::text
from app.date_change_requests r join app.milestones m on m.id = r.milestone_id
where r.status = 'approved' and r.kind = 'move' and r.to_date is not null and m.agreed_date is distinct from r.to_date
  and r.decided_at = (select max(r2.decided_at) from app.date_change_requests r2 where r2.milestone_id = r.milestone_id and r2.status = 'approved' and r2.kind = 'move');
insert into inv select 'T5 agreed dates on a project whose plan was never confirmed', m.id::text
from app.milestones m join app.projects p on p.id = m.project_id
where m.agreed_date is not null and not exists (select 1 from app.plan_snapshots s where s.project_id = p.id and s.status in ('confirmed','superseded'));
insert into inv select 'T6 task outside its milestone''s planned range', t.id::text
from app.tasks t join app.milestones m on m.id = t.milestone_id where t.planned_start < m.planned_start or t.planned_end > m.planned_end;

-- ===== Storage objects ========================================================================
insert into inv select 'O1 GC queue entry for a live file original', g.object_key
from app.gc_queue g join app.files f on f.object_key = g.object_key
-- A rejected (refused, aborted or expired) upload keeps its row and is queued for collection on
-- purpose; the collector (take_gc_batch) protects only live files that are not rejected.
where f.deleted_at is null and f.status <> 'rejected';
insert into inv select 'O1 GC queue entry for a current rendition of a live file', g.object_key
from app.gc_queue g join app.renditions r on r.object_key = g.object_key join app.files f on f.id = r.file_id
where r.superseded_at is null and f.deleted_at is null;
insert into inv select 'O1 GC queue entry for a live comment snapshot', g.object_key
from app.gc_queue g join app.comment_snapshots s on s.object_key = g.object_key;
insert into inv select 'O1 GC queue entry for a live decision export', g.object_key
from app.gc_queue g join app.decision_exports e on g.object_key in (e.object_key) ;
insert into inv select 'O2 object key outside its file''s prefix', f.id::text || ' ' || f.object_key
from app.files f where f.object_key not like 's/' || f.studio_id || '/p/' || f.project_id || '/f/' || f.id || '/%';
insert into inv select 'O2 rendition key outside its file''s prefix', r.id::text
from app.renditions r where r.object_key not like 's/' || r.studio_id || '/p/' || r.project_id || '/f/' || r.file_id || '/%';
insert into inv select 'O3 rendition of a file of another project', r.id::text
from app.renditions r join app.files f on f.id = r.file_id where f.project_id <> r.project_id;
insert into inv select 'O4 version item referencing a deleted file in a live version', vi.id::text
from app.version_items vi join app.versions v on v.id = vi.version_id join app.files f on f.id = vi.file_id
where v.deleted_at is null and f.deleted_at is not null and (v.ever_shared or v.ever_released);
insert into inv select 'O5 upload session active past expiry by > 1 day', u.id::text
from app.upload_sessions u where u.status = 'active' and u.expires_at < now() - interval '1 day';
insert into inv select 'O6 file stuck uploading with no upload session', f.id::text
from app.files f where f.status = 'uploading' and not exists (select 1 from app.upload_sessions u where u.file_id = f.id);
insert into inv select 'O7 dead or long-running job', j.kind || ' ' || j.status || ' ' || coalesce(j.last_error,'')
from app.jobs j where j.status = 'dead' or (j.status = 'running' and j.lease_expires_at < now() - interval '1 hour');

-- ===== Append-only history ====================================================================
insert into inv select 'H1 outbox copy of a history row that no longer exists', o.source_id
from app.notify_outbox o where o.source = 'history' and not exists (select 1 from app.project_history h where h.id::text = o.source_id);
insert into inv select 'H1 outbox copy of an audit row that no longer exists', o.source_id
from app.notify_outbox o where o.source = 'audit' and not exists (select 1 from app.audit_events a where a.id::text = o.source_id);
insert into inv select 'H2 outbox copy differs from its history row', o.source_id
from app.notify_outbox o join app.project_history h on h.id::text = o.source_id
where o.source = 'history' and (o.action, o.project_id, o.subject_id, o.at) is distinct from (h.kind, h.project_id, h.subject_id, h.at);
insert into inv select 'H3 history row of a decision with no subject row', h.id::text || ' ' || h.kind
from app.project_history h where
  (h.kind = 'plan_confirmed' and not exists (select 1 from app.plan_snapshots s where s.id = h.subject_id)) or
  (h.kind in ('date_change_approved','date_change_declined') and not exists (select 1 from app.date_change_requests r where r.id = h.subject_id)) or
  (h.kind in ('finals_released','finals_withdrawn') and not exists (select 1 from app.versions v where v.id = h.subject_id)) or
  (h.kind in ('feedback_sent','items_approved','extra_round_requested') and not exists (select 1 from app.rounds r where r.id = h.subject_id));
insert into inv select 'H4 xp_app holds UPDATE/DELETE on an append-only table', t
from unnest(array['app.audit_events','app.project_history','app.on_behalf_records','app.whatsapp_consent','app.privacy_requests']) t
where has_table_privilege('xp_app', t, 'UPDATE') or has_table_privilege('xp_app', t, 'DELETE');
insert into inv select 'H5 append-only trigger missing', t
from unnest(array['project_history','on_behalf_records','whatsapp_consent','privacy_requests']) t
where not exists (select 1 from pg_trigger g join pg_class c on c.oid = g.tgrelid where c.relname = t and g.tgname like '%append_only%');

-- ===== Audit project =========================================================================
insert into inv select 'A1 audit project_id not what its entry derives', a.id::text || ' ' || a.action || ' stored=' || coalesce(a.project_id::text,'null') || ' derived=' || coalesce(d::text,'null')
from app.audit_events a, lateral (select app.audit_project_of(a.studio_id, a.target_type, a.target_id, a.data) d) x
where d is not null and a.project_id is distinct from d;
insert into inv select 'A2 audit project_id of another studio or missing project', a.id::text
from app.audit_events a where a.project_id is not null and not exists (select 1 from app.projects p where p.id = a.project_id and p.studio_id = a.studio_id);
insert into inv select 'A3 outbox project differs from its audit row''s project', o.source_id || ' ' || o.action || ' outbox=' || coalesce(o.project_id::text,'null') || ' audit=' || coalesce(a.project_id::text,'null')
from app.notify_outbox o join app.audit_events a on a.id::text = o.source_id where o.source = 'audit' and o.project_id is distinct from a.project_id;
insert into inv select 'A4 audit actor of another studio', a.id::text
from app.audit_events a join app.users u on u.id = a.actor_user_id where u.studio_id <> a.studio_id;

-- ===== Notifications ==========================================================================
insert into inv select 'N1 send and its notice are for different people', s.id::text
from app.notify_sends s join app.notifications n on n.id = s.notice_id where n.user_id <> s.user_id;
insert into inv select 'N2 send status timestamps inconsistent', s.id::text || ' ' || s.status
from app.notify_sends s where (s.status in ('sent','delivered') and s.sent_at is null) or (s.status = 'delivered' and s.delivered_at is null)
   or (s.status in ('sent','delivered','failed','cancelled','skipped') and s.final_at is null and s.status <> 'sent');
insert into inv select 'N3 duplicate send per outbox/event/person/channel', s.outbox_id::text || ' ' || s.event || ' ' || s.user_id || ' ' || s.channel
from app.notify_sends s where s.outbox_id is not null and s.fallback_of is null
group by s.outbox_id, s.event, s.user_id, s.channel having count(*) > 1;
insert into inv select 'N4 notice for a client about a project they are not an active member of', n.id::text || ' ' || n.event
from app.notifications n join app.users u on u.id = n.user_id
where u.side = 'client' and n.project_id is not null
  and not exists (select 1 from app.project_members pm where pm.project_id = n.project_id and pm.user_id = n.user_id and pm.status = 'active');
insert into inv select 'N5 studio-side category delivered to a client', n.id::text || ' ' || n.category
from app.notifications n join app.users u on u.id = n.user_id
where u.side = 'client' and n.category in ('feedback','client_answers','my_work','team_recorded','client_delays','clashes','admin_alerts');
insert into inv select 'N5 client-side category delivered to a studio user', n.id::text || ' ' || n.category
from app.notifications n join app.users u on u.id = n.user_id
where u.side = 'studio' and n.category in ('reviews','plans_dates','rounds','delivery','recorded_for_you','studio_notes','reminders');
insert into inv select 'N6 send to a client about a project they are not an active member of', s.id::text || ' ' || s.event
from app.notify_sends s join app.users u on u.id = s.user_id
where u.side = 'client' and s.project_id is not null and s.status in ('queued','held','sending','sent','delivered')
  and not exists (select 1 from app.project_members pm where pm.project_id = s.project_id and pm.user_id = s.user_id and pm.status = 'active');
insert into inv select 'N7 WhatsApp sent after the person opted out', s.id::text
from app.notify_sends s join app.notify_profiles f on f.user_id = s.user_id
where s.channel = 'whatsapp' and s.status in ('sent','delivered') and f.whatsapp_opted_out_at is not null and s.sent_at > f.whatsapp_opted_out_at;
insert into inv select 'N8 live send to a deactivated or erased person', s.id::text || ' ' || s.status
from app.notify_sends s join app.users u on u.id = s.user_id where u.status = 'deactivated' and s.status in ('queued','held','sending');
insert into inv select 'N9 outbox row stuck (pending/leased over 1 hour, or lease expired long ago)', o.id::text || ' ' || o.action || ' ' || o.status
from app.notify_outbox o where o.status <> 'done' and o.created_at < now() - interval '1 hour';
insert into inv select 'N10 notice/send of another studio''s project', n.id::text
from app.notifications n join app.projects p on p.id = n.project_id where p.studio_id <> n.studio_id;
insert into inv select 'N11 email sent to a suppressed address', s.id::text
from app.notify_sends s join app.notify_profiles f on f.user_id = s.user_id
where s.channel = 'email' and s.status in ('sent','delivered') and f.email_suppressed_at is not null and s.sent_at > f.email_suppressed_at;
insert into inv select 'N12 erased person''s name or contact still in notification data', 'outbox ' || o.id::text
from app.users u join app.privacy_requests q on q.subject_user = u.id and q.kind = 'erasure'
join app.notify_outbox o on o.studio_id = u.studio_id and (o.actor_id = u.id) and o.data ? 'actor_name' and o.data->>'actor_name' <> 'Former client member' and o.data->>'actor_name' <> 'Former studio member'
where u.erased_at is not null;
insert into inv select 'N13 notification data of an erased person still present', 'user ' || u.id::text
from app.users u where u.erased_at is not null and (
  exists (select 1 from app.notifications n where n.user_id = u.id) or exists (select 1 from app.notify_sends s where s.user_id = u.id)
  or exists (select 1 from app.notify_profiles f where f.user_id = u.id) or exists (select 1 from app.notify_prefs p where p.user_id = u.id));

-- ===== Tenancy / people =======================================================================
insert into inv select 'P1 client member of a project of another company', pm.project_id::text || ' ' || pm.user_id::text
from app.project_members pm join app.client_users cu on cu.user_id = pm.user_id join app.projects p on p.id = pm.project_id
where cu.client_company_id <> p.client_company_id and pm.status <> 'removed';
insert into inv select 'P2 erased person still has contact, sign-in or is active', u.id::text
from app.users u where u.erased_at is not null and (u.email is not null or u.phone is not null or u.google_sub is not null or u.status <> 'deactivated'
  or exists (select 1 from app.sessions s where s.user_id = u.id));
insert into inv select 'P3 project contact not eligible', p.id::text
from app.projects p where p.contact_user_id is not null and not app.contact_eligible_raw(p.contact_user_id, p.studio_id);
insert into inv select 'P4 session of a deactivated user', s.id::text
from app.sessions s join app.users u on u.id = s.user_id where u.status = 'deactivated' and s.expires_at > now();
-- A client member always has a client role (current_user_has_project_cap joins it), a studio
-- member never has one (round 2, data).
insert into inv select 'P5 client member with no client role', pm.project_id::text || ' ' || pm.user_id::text
from app.project_members pm join app.users u on u.id = pm.user_id
where pm.role_id is null and u.side = 'client' and pm.status <> 'removed';
insert into inv select 'P6 studio member holding a client role', pm.project_id::text || ' ' || pm.user_id::text
from app.project_members pm join app.users u on u.id = pm.user_id
where pm.role_id is not null and u.side = 'studio' and pm.status <> 'removed';

-- ===== Sales ==================================================================================
-- Only an untouched lead (UNKNOWN, FU, NR, NC) counts tries, parks and has a retry; a closed lead
-- has neither (round 3, data #9).
insert into inv select 'SA1 parked lead at a status that counts no tries', p.id::text || ' ' || p.status
from app.sales_people p
where p.parked_at is not null and p.lane <> 'closed' and p.status <> all (array['UNKNOWN','FU','NR','NC']);
insert into inv select 'SA2 qualified lead with a retry date', p.id::text || ' ' || p.status
from app.sales_people p
where p.next_try_at is not null and p.lane <> 'closed' and p.status <> all (array['UNKNOWN','FU','NR','NC']);
insert into inv select 'SA3 closed lead still parked or with a retry', p.id::text || ' ' || p.status
from app.sales_people p
where p.lane = 'closed' and (p.parked_at is not null or p.next_try_at is not null);
-- A booking Google confirmed writes "Meeting booked" (an entry of kind meeting on the meeting). A
-- reservation Google never confirmed (`confirmed_at` empty) is kept on purpose and has none.
insert into inv select 'SA4 booked meeting ahead with no Meeting booked entry after 15 minutes', m.id::text
from app.sales_meetings m
where m.state = 'booked' and m.at > now() and m.created_at < now() - interval '15 minutes'
  and m.confirmed_at is not null
  and not exists (select 1 from app.sales_timeline t
                  where t.ref_id = m.id and t.kind = 'meeting' and t.data ->> 'reminder' is null
                    and t.summary like 'Meeting booked%');
insert into inv select 'SA5 answered call not counted', c.id::text
from app.sales_calls c where c.result = 'answered' and not c.counted;
insert into inv select 'SA6 more than one booked meeting ahead for one person and rep', m.person_id::text || ' ' || m.rep_id::text
from app.sales_meetings m where m.state = 'booked' and m.at > now()
group by m.person_id, m.rep_id having count(*) > 1;
-- Only a confirmed booking saves a Meet link (0146): one with a link and no confirmation is drift.
insert into inv select 'SA7 meeting with a Meet link that was never confirmed', m.id::text
from app.sales_meetings m where m.confirmed_at is null and m.meet_url is not null;
-- Only a call logged by hand can repeat a miss uncounted (D11); a portal call always counts.
insert into inv select 'SA8 portal call not counted', c.id::text
from app.sales_calls c where c.source <> 'phone' and not c.counted;
-- A closed lead has no tries: every way into the closed lane zeroes them (a status change, a
-- relane, an Undo, 0144 part 6), so a lead reopened later starts again (round 6, 1.3).
insert into inv select 'SA11 closed lead with tries', p.id::text || ' ' || p.status || ' ' || p.tries
from app.sales_people p
where p.lane = 'closed' and p.tries <> 0;
-- An open untouched lead with no day set whose tries reached the studio's retry limit is parked:
-- the miss that reaches it parks the lead (round 7, 2.8: data #8); a day the rep sets takes it
-- out of Parked with its count (B1, B9), so a dated one is fine. B20's recount stops one short of
-- the limit, so 0144 leaves none. Allowed only on the day a manager lowers the limit (such leads
-- park at their next miss).
insert into inv select 'SA13 open untouched lead at the retry limit not parked', p.id::text || ' ' || p.status || ' ' || p.tries
from app.sales_people p
where p.lane <> 'closed' and p.status = any (array['UNKNOWN','FU','NR']) and p.parked_at is null
  and p.follow_up_on is null
  and p.tries >= coalesce((select (s.value ->> 'max_tries')::int from app.sales_settings s
                           where s.studio_id = p.studio_id and s.key = 'day.retry'), 5);
-- (SA9, a do-not-contact lead with a follow-up ahead, was information only and always allowed:
-- dropped in round 5, 9.7. The lead is on no Today; its date stays for a rep who undoes it.)
-- A lead's lane is its status's lane: every status write copies it, and a relane moves every
-- lead at the status. A lead in another lane is counted, parked or shown by the wrong rules
-- (round 5, data #2: an Undo wrote back an old snapshot's lane).
insert into inv select 'SA10 lead lane differs from its status''s lane', p.id::text || ' ' || p.status || ' ' || p.lane || '<>' || s.lane
from app.sales_people p join app.sales_statuses s on s.studio_id = p.studio_id and s.code = p.status
where p.lane <> s.lane;

-- ===== Row-level security, as each active person ==============================================
do $rls$
declare
  u record; t record; n bigint; allowed uuid[]; v_side text; v_scope text;
  studio_only text[] := array['tasks','milestone_assignees','client_delay_flags','milestone_templates','template_milestones',
     'working_calendar','holidays','comment_assignments','comment_snapshots','jobs','audit_events','notify_sends',
     'notify_channel_state','decision_exports','privacy_requests','media_batch','gc_queue','upload_sessions_other',
     'ops_checks','ops_samples','ops_backup_runs','ops_sign_in_alerts','notify_outbox','notify_provider_events','sessions','otp_challenges'];
  q text;
begin
  for u in select x.id, x.side, x.studio_id from app.users x where x.status = 'active' order by x.side, x.id limit 60 loop
    select r.project_scope into v_scope from app.studio_memberships m join app.roles r on r.id = m.role_id where m.user_id = u.id;
    if u.side = 'studio' and v_scope = 'all' then
      select array_agg(id) into allowed from app.projects where studio_id = u.studio_id;
    else
      select array_agg(project_id) into allowed from app.project_members where user_id = u.id and status = 'active';
    end if;
    allowed := coalesce(allowed, '{}');
    perform set_config('app.user_id', u.id::text, true);
    perform set_config('dv.allowed', array_to_string(allowed, ','), true);
    execute 'set local role xp_app';
    -- project-scoped tables: nothing outside the person's projects. Except a studio user's own
    -- audit entries: the audit policy (DATA-6, 0032) lets them read what they did, on any
    -- project, and the per-person limits count those entries; e.g. a sales rep who onboards a
    -- company writes `project.created` and `sales.onboarded` of a draft project they are not on.
    for t in select c.relname from pg_class c join pg_namespace s on s.oid = c.relnamespace
             join pg_attribute a on a.attrelid = c.oid and a.attname = 'project_id' and not a.attisdropped
             where s.nspname = 'app' and c.relkind = 'r' and has_table_privilege('xp_app', c.oid, 'SELECT') loop
      begin
        execute format('select count(*) from app.%I where project_id is not null and not (project_id = any (string_to_array(current_setting(''dv.allowed''), '','')::uuid[]))%s', t.relname,
          case when t.relname = 'audit_events' then ' and actor_user_id is distinct from current_setting(''app.user_id'')::uuid' else '' end) into n;
        if n > 0 then insert into inv values ('S1 ' || u.side || ' sees rows of projects outside their own: ' || t.relname, u.id::text || ' n=' || n); end if;
      exception when insufficient_privilege then null; end;
    end loop;
    -- other studios' rows
    for t in select c.relname from pg_class c join pg_namespace s on s.oid = c.relnamespace
             join pg_attribute a on a.attrelid = c.oid and a.attname = 'studio_id' and not a.attisdropped
             where s.nspname = 'app' and c.relkind = 'r' and has_table_privilege('xp_app', c.oid, 'SELECT') loop
      begin
        execute format('select count(*) from app.%I where studio_id <> %L', t.relname, u.studio_id) into n;
        if n > 0 then insert into inv values ('S2 sees another studio''s rows: ' || t.relname, u.id::text || ' n=' || n); end if;
      exception when insufficient_privilege then null; end;
    end loop;
    if u.side = 'client' then
      foreach q in array studio_only loop
        begin
          execute format('select count(*) from app.%I', q) into n;
          if n > 0 then insert into inv values ('S3 client sees a studio-only table: ' || q, u.id::text || ' n=' || n); end if;
        exception when undefined_table or insufficient_privilege then null; end;
      end loop;
      execute 'select count(*) from app.comments where side = ''studio'' or status = ''logged''' into n;
      if n > 0 then insert into inv values ('S4 client sees studio or logged comments', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.versions where visibility <> ''shared'' and released_at is null' into n;
      if n > 0 then insert into inv values ('S5 client sees internal versions', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.files f where f.purpose <> ''brief'' and not exists (select 1 from app.version_items vi join app.versions v on v.id = vi.version_id where vi.file_id = f.id and v.deleted_at is null and (v.visibility = ''shared'' or v.released_at is not null))' into n;
      if n > 0 then insert into inv values ('S6 client sees files that are in no shared or released version', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.renditions r where not exists (select 1 from app.version_items vi join app.versions v on v.id = vi.version_id where vi.file_id = r.file_id and (v.visibility = ''shared'' or v.released_at is not null)) and not exists (select 1 from app.files f where f.id = r.file_id and f.purpose = ''brief'')' into n;
      if n > 0 then insert into inv values ('S6 client sees renditions of unshared files', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.rounds r where not exists (select 1 from app.versions v where v.id = r.version_id and (v.visibility = ''shared'' or v.released_at is not null))' into n;
      if n > 0 then insert into inv values ('S6 client sees rounds of versions they cannot see', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.notifications where user_id <> current_setting(''app.user_id'')::uuid' into n;
      if n > 0 then insert into inv values ('S7 sees other people''s notices', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.users x where x.side = ''client'' and x.id <> current_setting(''app.user_id'')::uuid and not exists (select 1 from app.project_members pm where pm.user_id = x.id and pm.project_id = any (string_to_array(current_setting(''dv.allowed''), '','')::uuid[]))' into n;
      if n > 0 then insert into inv values ('S8 client sees client people outside their projects', u.id::text || ' n=' || n); end if;
      -- DATA-5 (0032): a client reads the company links of their own companies, no others.
      execute 'select count(*) from app.client_users cu where cu.client_company_id not in (select app.my_company_ids())' into n;
      if n > 0 then insert into inv values ('S9 client sees company links of companies that are not theirs (client_users)', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.project_members where role_id is null' into n;
      if n > 0 then insert into inv values ('S10 client sees studio assignees (project_members)', u.id::text || ' n=' || n); end if;
      execute 'select count(*) from app.notify_profiles where user_id <> current_setting(''app.user_id'')::uuid' into n;
      if n > 0 then insert into inv values ('S11 client sees other people''s notification profiles', u.id::text || ' n=' || n); end if;
      begin
      execute 'select count(*) from app.live_events where audience = ''studio'' or (audience = ''user'' and user_id <> current_setting(''app.user_id'')::uuid)' into n;
      if n > 0 then insert into inv values ('S12 client reads studio/other-user live hints', u.id::text || ' n=' || n); end if;
      exception when insufficient_privilege then null; end;
    end if;
    execute 'reset role';
  end loop;
exception when others then
  execute 'reset role';
  insert into inv values ('S0 RLS check aborted', sqlerrm);
end $rls$;

select code, count(*), left(string_agg(detail, '; ' order by detail), 300) from inv group by code order by code;
rollback;
