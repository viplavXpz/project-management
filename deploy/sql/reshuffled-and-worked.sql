-- Read-only. Run BEFORE a release that carries migration 0144 (docs/operations/deploy.md, the
-- release notes): open, qualified leads that the old rule moved and whose new rep has worked them
-- since the move (a status, call, WhatsApp or email entry of theirs: the same work 0144 counts).
-- 0144 must leave these with the new rep.
select count(*) from app.sales_people p
where p.reshuffled_at is not null and p.lane <> 'closed'
  and p.status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
  and exists (select 1 from app.sales_timeline t
              where t.person_id = p.id and t.kind in ('status', 'call', 'whatsapp', 'email')
                and t.at > p.reshuffled_at and t.actor_id = p.owner_id);
