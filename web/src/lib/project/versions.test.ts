import { describe, expect, it } from 'vitest';
import type { ItemStudio, VersionStudio } from '$lib/media/types';
import {
	carryCandidates,
	clientFullTitle,
	clientReviewVersions,
	currentExrView,
	fileStatus,
	groupByMilestone,
	hasOpenFinal,
	latestShared,
	projectCaps,
	shareBlockReason,
	versionActions
} from './versions';

function item(slot: string, status = 'ready', extra: Partial<ItemStudio['file']> = {}): ItemStudio {
	return {
		id: `i-${slot}`,
		slot_id: slot,
		slot_name: `Slot ${slot}`,
		position: 0,
		file: {
			id: `f-${slot}`,
			purpose: 'review',
			media_kind: 'video',
			status,
			original_name: `${slot}_by_arun.mov`,
			size_bytes: 10,
			flags: [],
			...extra
		}
	};
}

function version(over: Partial<VersionStudio> = {}): VersionStudio {
	return {
		id: 'v1',
		milestone_id: 'm1',
		kind: 'review',
		number: 1,
		visibility: 'internal',
		ever_shared: false,
		watermark_mode: 'inherit',
		created_by: 'Studio',
		created_by_me: false,
		created_at: '2026-12-01T10:00:00Z',
		may_share: false,
		may_ask_qc: false,
		items: [item('a')],
		...over
	};
}

const lead = new Set(['version.view_internal', 'version.upload', 'version.share', 'watermark.manage', 'project.edit']);
const artist = new Set(['version.view_internal', 'version.upload']);
const ctx = { caps: lead, milestoneKind: 'review' as const, archived: false };

describe('fileStatus', () => {
	it('every_status_has_text_and_failures_a_reason', () => {
		expect(fileStatus({ status: 'uploading' }).label).toBe('Uploading');
		expect(fileStatus({ status: 'uploaded' }).label).toBe('Processing');
		expect(fileStatus({ status: 'processing' }).label).toBe('Processing');
		expect(fileStatus({ status: 'ready' })).toMatchObject({ label: 'Ready', tone: 'ok' });
		expect(fileStatus({ status: 'corrupt' }).reason).toMatch(/upload it again/i);
		expect(fileStatus({ status: 'failed', failure_code: 'psd_no_composite' }).reason).toMatch(/Maximize Compatibility/);
		expect(fileStatus({ status: 'failed', failure_code: 'something_new' }).reason).toMatch(/could not be prepared/);
	});
});

describe('versionActions', () => {
	it('lead_can_share_ready_internal_review_version', () => {
		const a = versionActions(version(), ctx);
		expect(a).toMatchObject({ share: true, shareBlocked: null, unshare: false, edit: true, remove: true, watermark: true });
	});
	it('artist_gets_no_share_or_delete', () => {
		const a = versionActions(version(), { ...ctx, caps: artist });
		expect(a).toMatchObject({ share: false, unshare: false, edit: true, remove: false, watermark: false, reprocess: true });
	});
	it('shared_version_is_frozen_and_can_be_unshared_not_deleted', () => {
		const a = versionActions(version({ visibility: 'shared', ever_shared: true }), ctx);
		expect(a).toMatchObject({ share: false, unshare: true, edit: false, remove: false });
	});
	it('unshared_again_stays_frozen_and_undeletable', () => {
		const a = versionActions(version({ ever_shared: true }), ctx);
		expect(a).toMatchObject({ share: true, edit: false, remove: false });
	});
	it('whoever may share reads why it is blocked, also without version.share (I4)', () => {
		const half = version({ may_share: true, items: [item('a', 'processing')] });
		const a = versionActions(half, { ...ctx, caps: artist });
		expect(a.share).toBe(false);
		expect(a.shareBlocked).toMatch(/1 file still processing/);
		expect(versionActions({ ...half, may_share: false }, { ...ctx, caps: artist }).shareBlocked).toBeNull();
		expect(versionActions(half, { ...ctx, caps: artist, milestoneKind: 'internal' }).shareBlocked).toBeNull();
	});
	it('nothing is added, replaced or deleted while a share waits', () => {
		const v = version({ share_pending: { asked_by: 'Arjun', asked_by_me: true, due_at: '2026-12-01T10:05:00Z' } });
		expect(versionActions(v, ctx)).toMatchObject({ edit: false, remove: false });
	});
	it('internal_milestone_never_offers_share', () => {
		expect(versionActions(version(), { ...ctx, milestoneKind: 'internal' }).share).toBe(false);
	});
	it('finals_are_released_elsewhere_not_shared', () => {
		const a = versionActions(version({ kind: 'final' }), ctx);
		expect(a.share).toBe(false);
		expect(a.unshare).toBe(false);
		expect(a.edit).toBe(false); // needs final.upload
		expect(versionActions(version({ kind: 'final' }), { ...ctx, caps: new Set(['final.upload']) }).edit).toBe(true);
	});
	it('archived_project_offers_no_edit', () => {
		const a = versionActions(version(), { ...ctx, archived: true });
		expect(a.edit).toBe(false);
		expect(a.shareBlocked).toMatch(/archived/);
	});
	it('archived_project_offers_no_delete (F-5)', () => {
		expect(versionActions(version(), { ...ctx, archived: true }).remove).toBe(false);
	});
	it('creator_may_delete_own_unshared_version (P-7)', () => {
		const mine = { ...version(), created_by_me: true } as VersionStudio;
		expect(versionActions(mine, { ...ctx, caps: artist }).remove).toBe(true);
		expect(versionActions(version(), { ...ctx, caps: artist }).remove).toBe(false);
		// Their own, but shared once: kept for the record.
		expect(versionActions({ ...mine, ever_shared: true }, { ...ctx, caps: artist }).remove).toBe(false);
	});
	it('preview_offers_no_writes (P-15)', () => {
		const a = versionActions(version(), { ...ctx, readOnly: true });
		expect(a).toMatchObject({ share: false, unshare: false, edit: false, remove: false, watermark: false, reprocess: false });
	});
});

describe('client numbering and lists', () => {
	it('names_the_milestone_with_the_client_number (P-13)', () => {
		expect(clientFullTitle({ client_number: 2 }, 'Storyboard')).toBe('Storyboard · Version 2');
		expect(clientFullTitle({ client_number: 2 }, null)).toBe('Version 2');
	});
	it('lists_review_versions_only_never_finals (QA3-1)', () => {
		const list = clientReviewVersions([
			{ id: 'a', kind: 'review' },
			{ id: 'b', kind: 'final' }
		]);
		expect(list.map((v) => v.id)).toEqual(['a']);
	});
	it('preselects_the_current_exr_view (P-8; ACES is the default, Plan 3B D14)', () => {
		expect(currentExrView(item('a').file)).toBe('aces_sdr');
		expect(currentExrView({ ...item('a').file, exr_view: null })).toBe('aces_sdr');
		expect(currentExrView({ ...item('a').file, exr_view: 'aces_sdr' })).toBe('aces_sdr');
		expect(currentExrView({ ...item('a').file, exr_view: 'standard' })).toBe('standard');
	});
	it('withdrawn_final_is_not_open (Plan 3B D11)', () => {
		const released = { released_at: '2026-12-01T10:00:00Z', ever_released: true, withdrawn_at: null };
		const withdrawn = { released_at: null, ever_released: true, withdrawn_at: '2026-12-04T10:00:00Z' };
		const unreleased = { released_at: null, ever_released: false, withdrawn_at: null };
		expect(hasOpenFinal([])).toBe(false);
		expect(hasOpenFinal([released])).toBe(false);
		expect(hasOpenFinal([released, withdrawn])).toBe(false);
		expect(hasOpenFinal([withdrawn, unreleased])).toBe(true);
	});
});

describe('shareBlockReason', () => {
	it('names_files_still_processing_or_failed', () => {
		expect(shareBlockReason(version({ items: [] }), ctx)).toMatch(/at least one file/);
		expect(shareBlockReason(version({ items: [item('a'), item('b', 'processing')] }), ctx)).toBe(
			'Wait until every file is ready: 1 file still processing (Slot b).'
		);
		expect(shareBlockReason(version({ items: [item('a', 'failed'), item('b', 'corrupt')] }), ctx)).toMatch(
			/^2 files could not be prepared \(Slot a, Slot b\)/
		);
	});
});

describe('carryCandidates', () => {
	it('offers_slots_of_earlier_versions_from_the_newest_that_has_them', () => {
		const v1 = version({ id: 'v1', number: 1, items: [item('a'), item('b')] });
		const v2 = version({ id: 'v2', number: 2, items: [item('a')] });
		const v3 = version({ id: 'v3', number: 3, items: [] });
		const other = version({ id: 'x', milestone_id: 'm2', number: 1, items: [item('z')] });
		expect(carryCandidates(v3, [v1, v2, v3, other])).toEqual([
			{ slotId: 'a', slotName: 'Slot a', fromVersionId: 'v2', fromTitle: 'Draft 2' },
			{ slotId: 'b', slotName: 'Slot b', fromVersionId: 'v1', fromTitle: 'Draft 1' }
		]);
		expect(carryCandidates(v1, [v1, v2, v3])).toEqual([]);
	});
});

describe('grouping', () => {
	it('groups_in_milestone_order_and_picks_latest_shared', () => {
		const ms = [
			{ id: 'm2', position: 1 },
			{ id: 'm1', position: 0 }
		];
		const vs = [version({ id: 'a', number: 1 }), version({ id: 'b', number: 2 }), version({ id: 'c', milestone_id: 'm2' })];
		const g = groupByMilestone(ms, vs, (x, y) => y.number - x.number);
		expect(g.map((x) => x.milestone.id)).toEqual(['m1', 'm2']);
		expect(g[0].versions.map((v) => v.id)).toEqual(['b', 'a']);
		expect(
			latestShared([
				{ id: 1, kind: 'review', shared_at: '2026-12-01T00:00:00Z' },
				{ id: 2, kind: 'review', shared_at: '2026-12-03T00:00:00Z' },
				{ id: 3, kind: 'final', shared_at: '2026-12-09T00:00:00Z' },
				{ id: 4, kind: 'review', shared_at: null }
			])?.id
		).toBe(2);
		expect(latestShared([])).toBeNull();
	});
});

describe('what a waiting or failed file says (MEDIA-2, 4, 5, 19)', () => {
	it('says how many are ahead, and that a re-process is under way', () => {
		const waiting = fileStatus({ status: 'processing', failure_code: null, queue_ahead: 2 });
		expect(waiting.label).toBe('Waiting in line (2 ahead)');
		expect(fileStatus({ status: 'processing', failure_code: null, queue_ahead: 0 }).label).toBe('Processing');
		expect(fileStatus({ status: 'ready', failure_code: null, reprocessing: true }).label).toBe('Re-processing');
		expect(fileStatus({ status: 'ready', failure_code: null }).label).toBe('Ready');
	});

	it('words an unreadable file by its kind, never "video" for a still', () => {
		const image = fileStatus({ status: 'failed', failure_code: 'unsupported_codec', media_kind: 'image' });
		expect(image.reason).toMatch(/image/);
		expect(image.reason).not.toMatch(/video/i);
		const video = fileStatus({ status: 'failed', failure_code: 'unsupported_codec', media_kind: 'video' });
		expect(video.reason).toMatch(/video/i);
		expect(fileStatus({ status: 'failed', failure_code: 'incomplete_file', media_kind: 'image' }).reason).toMatch(/cut off/);
		expect(fileStatus({ status: 'failed', failure_code: 'no_video_track', media_kind: 'video' }).reason).toMatch(/no picture/);
	});

	it('says when it was the system, not the file', () => {
		const r = fileStatus({ status: 'failed', failure_code: 'storage_unavailable' }).reason;
		expect(r).toMatch(/our side/);
	});
});

import { listTitle, versionStanding } from './versions';
describe('listTitle and versionStanding', () => {
	const base = { number: 3, client_number: null, kind: 'review', ever_shared: false, released_at: null } as never;
	it('a draft is Draft N until shared, then the number the client reads', () => {
		expect(listTitle(base)).toBe('Draft 3');
		expect(listTitle({ ...(base as object), client_number: 1 } as never)).toBe('Version 1');
		expect(listTitle({ ...(base as object), kind: 'final' } as never)).toBe('Final 3');
	});
	it('says what it waits for, in words', () => {
		const file = (status: string) => ({ file: { status } });
		const v = (visibility: string, ...items: string[]) => ({ visibility, released_at: null, kind: 'review', items: items.map(file) }) as never;
		expect(versionStanding(v('internal', 'ready'))).toEqual({ kind: 'not_started', text: 'Draft' });
		expect(versionStanding(v('shared', 'ready'))).toEqual({ kind: 'with_client', text: 'With the client' });
		expect(versionStanding(v('internal', 'ready', 'processing', 'uploading'))).toEqual({ kind: 'in_progress', text: 'Preparing 2 files' });
		expect(versionStanding(v('internal', 'failed', 'ready'))).toEqual({ kind: 'at_risk', text: 'A file failed' });
	});
});

import { mineFirst } from './versions';
describe('mineFirst', () => {
	it('puts the milestones an artist works on first, keeping plan order inside each part', () => {
		const g = (id: string, assignees: string[] = [], tasks: string[] = []) => ({
			id,
			milestone: { assignees: assignees.map((user_id) => ({ user_id })), tasks: tasks.map((u) => ({ assignee: { user_id: u } })) }
		});
		const out = mineFirst([g('a'), g('b', ['me']), g('c'), g('d', [], ['me'])], 'me');
		expect(out.map((x) => x.id)).toEqual(['b', 'd', 'a', 'c']);
	});
});

describe('latestShared', () => {
	it('takes the higher number of two shared in the same second, whatever their order', () => {
		const v = (n: number) => ({ kind: 'review', shared_at: '2026-12-02T06:00:00Z', client_number: n });
		expect(latestShared([v(1), v(2)])?.client_number).toBe(2);
		expect(latestShared([v(2), v(1)])?.client_number).toBe(2);
	});
});

describe('projectCaps', () => {
	const role = ['project.view', 'version.upload', 'version.share', 'client.invite'];
	it('takes the project’s own rights where the person is on it (D1, D2)', () => {
		// An artist on a colleague's project: their role holds the share, the project does not.
		const me = { studio_caps: role, project_caps: { p1: ['project.view', 'version.upload', 'client.invite'] } };
		expect(projectCaps(me, 'p1').has('version.share')).toBe(false);
		expect(projectCaps(me, 'p1').has('client.invite')).toBe(true);
		// A QC guest: a freelancer's rights only.
		const guest = { studio_caps: role, project_caps: { p1: ['project.view', 'version.upload'] } };
		expect([...projectCaps(guest, 'p1')].sort()).toEqual(['project.view', 'version.upload']);
	});
	it('falls back to the role with no membership (a role reaching every project)', () => {
		const lead = { studio_caps: role, project_caps: {} };
		expect(projectCaps(lead, 'p2').has('version.share')).toBe(true);
		expect(projectCaps(lead, null).has('version.share')).toBe(true);
		expect(projectCaps(null, 'p1').size).toBe(0);
	});
});
