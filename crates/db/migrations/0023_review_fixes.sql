-- Plan 4 fix migration (Slice D, owner-approved): three schema gaps found by slices A and B.
--
-- 1. A studio context may clear a client's unsent check (`pending_verdict`) in the same update
--    that moves the comment out of `addressed` (Slice B closed such rows with a savepoint and
--    skipped them on `comments_verdict_check`). It may only clear it, never set it, and only
--    on that move; hold-backs stay out of its reach.
-- 2. `app.client_review_started(version)`: whether the client has started on a version, as the
--    studio may know it without seeing anything (D24, D39): a draft, an unsent check, a round
--    or an approval (recorded ones included). A boolean only: no count, no content.
-- 3. A conflict flag's active pair is unique per side: the client's flag of a pair and the
--    studio's flag of the same pair are independent (the client must not learn of a studio flag
--    through `already_flagged`).
-- 4. The worker reads a comment's number and side (Slice C): a pin snapshot draws the number,
--    and the worker checks it snapshots only sent client comments. Never the body.

------------------------------------------------------------------------------------------
-- 1. The studio clears an unsent check when it moves a comment out of `addressed`
------------------------------------------------------------------------------------------

create or replace function app.guard_comment_update() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
declare
    v_side text;
begin
    if app.current_user_id() is null then
        return new;
    end if;
    v_side := app.current_side();
    if (new.side, new.project_id, new.milestone_id, new.version_id, new.version_item_id,
        new.slot_id, new.file_id, new.author_id, new.logged_by, new.reopens_comment_id,
        new.created_at, new.studio_id)
       is distinct from
       (old.side, old.project_id, old.milestone_id, old.version_id, old.version_item_id,
        old.slot_id, old.file_id, old.author_id, old.logged_by, old.reopens_comment_id,
        old.created_at, old.studio_id) then
        raise exception 'comment_fixed' using errcode = 'P0001';
    end if;
    if (new.body, new.anchor_kind, new.x, new.y, new.w, new.h, new.frame_index, new.fps_num,
        new.fps_den, new.range_start, new.range_end, new.pin)
       is distinct from
       (old.body, old.anchor_kind, old.x, old.y, old.w, old.h, old.frame_index, old.fps_num,
        old.fps_den, old.range_start, old.range_end, old.pin)
       and not (old.status in ('pending', 'logged')
                or (old.side = 'studio' and old.status = 'open')) then
        raise exception 'comment_sent' using errcode = 'P0001';
    end if;
    if v_side = 'studio' then
        if old.status = 'pending' or new.status = 'pending' then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        if (new.held_back_by, new.held_back_at)
           is distinct from (old.held_back_by, old.held_back_at) then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        -- The one change the studio may make to a check: clear it while moving the comment
        -- out of `addressed` (the check no longer applies to anything).
        if new.pending_verdict is distinct from old.pending_verdict
           and not (new.pending_verdict is null
                    and old.status = 'addressed' and new.status <> 'addressed') then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
    else
        if old.status = 'logged' or new.status = 'logged' then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        if not app.review_window_open()
           and ((new.status, new.number, new.round_id, new.sent_at, new.pending_verdict,
                 new.not_changing_reason, new.addressed_in_version_id)
                is distinct from
                (old.status, old.number, old.round_id, old.sent_at, old.pending_verdict,
                 old.not_changing_reason, old.addressed_in_version_id)
                or ((new.held_back_by, new.held_back_at)
                    is distinct from (old.held_back_by, old.held_back_at)
                    and old.author_id is distinct from app.current_user_id())) then
            raise exception 'review_window_closed' using errcode = 'P0001';
        end if;
    end if;
    return new;
end
$$;

------------------------------------------------------------------------------------------
-- 2. Whether the client has started on a version (D24, D39)
------------------------------------------------------------------------------------------

-- True when the version has a client draft (held back or not), a client comment sent or
-- recorded on it, an unsent check on a comment it addressed, a round or an approval (recorded
-- ones included). SECURITY DEFINER so a studio context learns this one bit about drafts and
-- checks it cannot read; false for a version the caller cannot see.
create function app.client_review_started(p_version uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.versions v
        where v.id = p_version
          and v.studio_id = app.current_studio_id()
          and v.project_id in (select app.visible_project_ids())
          and v.deleted_at is null
          and (
              exists (select 1 from app.comments c
                      where c.version_id = v.id and c.side = 'client'
                        and c.status <> 'logged' and c.deleted_at is null)
              or exists (select 1 from app.comments c
                         where c.addressed_in_version_id = v.id
                           and c.pending_verdict is not null)
              or exists (select 1 from app.rounds r where r.version_id = v.id)
              or exists (select 1 from app.approvals a where a.version_id = v.id)
          )
    )
$$;
revoke all on function app.client_review_started(uuid) from public;
grant execute on function app.client_review_started(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 3. One active flag of a pair per side
------------------------------------------------------------------------------------------

drop index app.conflict_flags_active_pair_key;
create unique index conflict_flags_active_pair_key
    on app.conflict_flags (comment_a, comment_b, side)
    where cleared_at is null;

------------------------------------------------------------------------------------------
-- 4. The worker reads a comment's number and side (never its words)
------------------------------------------------------------------------------------------

grant select (number, side) on app.comments to xp_worker;
