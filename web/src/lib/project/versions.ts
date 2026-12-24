/**
 * Pure rules for the versions and review pages (Plan 3, Task 18): titles, status sentences,
 * which actions a person is offered, and carry-over candidates. The API decides; these only
 * keep the pages from offering what the API would refuse (capabilities come from `GET /api/me`,
 * the state rules mirror `domain::media`). No `$app` imports, so it is unit-tested in Node.
 */
import { dayAt, STUDIO_ZONE } from '$lib/format';
import { FILE_FAILURE_TEXT, failureSentence } from '$lib/admin/errors';
import type { FileStudio, ItemStudio, VersionClient, VersionStudio } from '$lib/media/types';

export type MilestoneKind = 'review' | 'internal' | 'delivery';

/**
 * Fields the API adds in the Plan 3 gate round (fix contract 6) that the generated contract
 * (`schema.d.ts`) does not carry yet. NOTE: once `npm run gen:api` runs after the merge, these
 * become plain `VersionStudio['created_by_me']` and `FileStudio['exr_view']`; drop the local
 * types then. Optional here, so pages keep working against an API without them.
 */
export type VersionGateFields = { created_by_me?: boolean };
export type FileGateFields = { exr_view?: string | null };

/** The colour view an EXR was last prepared with (preselected for a re-process, P-8). ACES is
 *  the default (Plan 3B D14): a file with no view recorded is read with ACES, like the worker. */
export function currentExrView(f: FileStudio): 'standard' | 'aces_sdr' {
	return (f as FileStudio & FileGateFields).exr_view === 'standard' ? 'standard' : 'aces_sdr';
}

/** The EXR colour views in the order offered, with their labels (Plan 3B D14). */
export const EXR_VIEWS = [
	{ value: 'aces_sdr', label: 'ACES (default)' },
	{ value: 'standard', label: 'Standard (no tone curve)' }
] as const;

/**
 * Whether a final version is still open for masters: never released. A withdrawn final (released
 * once, then taken back, Plan 3B D11) stays frozen, so it does not count and another final
 * version can be started beside it.
 */
export function hasOpenFinal(finals: { released_at?: string | null; ever_released: boolean }[]): boolean {
	return finals.some((v) => !v.released_at && !v.ever_released);
}

/** "V3" for the studio (its own numbering over every version of the milestone). */
export function studioTitle(v: Pick<VersionStudio, 'number'>): string {
	return `V${v.number}`;
}

/** "Version 1": the client's numbering, among the versions shown to them only. */
export function clientTitle(v: Pick<VersionClient, 'client_number'>): string {
	return `Version ${v.client_number}`;
}

/**
 * "Storyboard · Version 1" (P-13): client numbers count per milestone, so outside the
 * milestone's own list the milestone name tells two "Version 1"s apart.
 */
export function clientFullTitle(v: Pick<VersionClient, 'client_number'>, milestoneName: string | null | undefined): string {
	return milestoneName ? `${milestoneName} · ${clientTitle(v)}` : clientTitle(v);
}

/** The versions a client's Versions page lists: review versions only (QA3-1). Released finals
 *  are on Final delivery as "Final N", never here. */
export function clientReviewVersions<V extends { kind: string }>(versions: V[]): V[] {
	return versions.filter((v) => v.kind !== 'final');
}

/** "Wed 2 Dec" (in the studio's time zone; the one short form, review 2.2). */
export function shortDay(instant: string): string {
	return dayAt(instant, STUDIO_ZONE);
}

export type StatusTone = 'busy' | 'ok' | 'bad';

export interface FileStatusView {
	/** One or two words, always shown as text (colour is never the only signal). */
	label: string;
	/** A text glyph shown next to the label, hidden from screen readers. */
	icon: string;
	tone: StatusTone;
	/** A sentence for failures: what went wrong and what to do. */
	reason?: string;
}

/** A file's processing state as words, an icon and (for failures) a reason sentence. */
export function fileStatus(
	f: Pick<FileStudio, 'status' | 'failure_code'> & {
		media_kind?: string | null;
		queue_ahead?: number | null;
		reprocessing?: boolean;
	}
): FileStatusView {
	switch (f.status) {
		case 'uploading':
			return { label: 'Uploading', icon: '↑', tone: 'busy' };
		case 'uploaded':
		case 'processing':
			// MEDIA-4: how many jobs come first, so a long wait is not a mystery.
			if (f.queue_ahead != null && f.queue_ahead > 0)
				return {
					label: `Waiting in line (${f.queue_ahead} ahead)`,
					icon: '…',
					tone: 'busy'
				};
			return { label: 'Processing', icon: '…', tone: 'busy' };
		case 'ready':
			// MEDIA-19: a queued or running re-process is not "ready" yet; the old preview still works.
			if (f.reprocessing) return { label: 'Re-processing', icon: '…', tone: 'busy' };
			return { label: 'Ready', icon: '✓', tone: 'ok' };
		case 'corrupt':
			return {
				label: 'Corrupt',
				icon: '✕',
				tone: 'bad',
				reason: FILE_FAILURE_TEXT.corrupt
			};
		case 'rejected':
			return {
				label: 'Upload stopped',
				icon: '✕',
				tone: 'bad',
				reason: 'This upload never finished. Upload the file again.'
			};
		default:
			return {
				label: 'Failed',
				icon: '✕',
				tone: 'bad',
				reason: failureSentence(f.failure_code, f.media_kind)
			};
	}
}

/** Whether a file has finished processing, one way or the other (no more polling needed). */
export function isSettled(status: string): boolean {
	return status === 'ready' || status === 'failed' || status === 'corrupt' || status === 'rejected';
}

/** Whether a version's items can still change: never once it was shared or released (D7). */
export function itemsEditable(v: Pick<VersionStudio, 'ever_shared' | 'released_at'>): boolean {
	return !v.ever_shared && !v.released_at;
}

export interface VersionContext {
	/** The caller's capabilities on this project (studio role plus project role). */
	caps: ReadonlySet<string>;
	/** The milestone the version belongs to. */
	milestoneKind: MilestoneKind;
	archived: boolean;
	/** A preview-as session: viewing only, every write is refused (P-15). */
	readOnly?: boolean;
}

export interface VersionActions {
	/** Share with the client is offered (it may still be blocked, see `shareBlocked`). */
	share: boolean;
	/** Why Share cannot be pressed right now, as a sentence; null when it can. */
	shareBlocked: string | null;
	unshare: boolean;
	/** Add, replace, carry over and remove items, and upload into slots. */
	edit: boolean;
	/** Delete (only for versions never shared, and only for people the API lets delete any). */
	remove: boolean;
	watermark: boolean;
	reprocess: boolean;
}

/** What the caller is offered on a studio version: only what the API would allow. */
export function versionActions(v: VersionStudio, ctx: VersionContext): VersionActions {
	const has = (c: string) => ctx.caps.has(c);
	const review = v.kind === 'review';
	const writeCap = review ? 'version.upload' : 'final.upload';
	// A version whose share waits for its time stays as it is until then.
	const editable = itemsEditable(v) && !v.share_pending;
	const sharer = has('version.share');
	if (ctx.readOnly) {
		// Preview-as: the API refuses every write (`preview_read_only`), so none is offered.
		return { share: false, shareBlocked: null, unshare: false, edit: false, remove: false, watermark: false, reprocess: false };
	}
	const shareable = review && v.visibility !== 'shared' && ctx.milestoneKind !== 'internal';
	const share = shareable && sharer;
	const mine = (v as VersionStudio & VersionGateFields).created_by_me === true;
	return {
		share,
		// For everybody who may share, the artists too (`may_share`).
		shareBlocked: share || (shareable && v.may_share) ? shareBlockReason(v, ctx) : null,
		unshare: review && sharer && v.visibility === 'shared',
		edit: has(writeCap) && editable && !ctx.archived,
		// The API lets people who may share delete any never-shared version, and the creator
		// their own (`created_by_me`, P-7); nothing on an archived project (F-5).
		remove: editable && !ctx.archived && (sharer || (mine && has(writeCap))),
		watermark: has('watermark.manage'),
		reprocess: has('version.upload') && !ctx.archived
	};
}

/** Who a draft waits for: "Omar", "Omar and Meera". */
export function uploaderNames(names: readonly string[]): string {
	const said = names.map((n) => (n === 'Studio' ? 'someone at the studio' : n));
	return said.length <= 1 ? (said[0] ?? 'someone') : `${said.slice(0, -1).join(', ')} and ${said.at(-1)}`;
}

/** Why a review version cannot be shared yet (the API's refusals, as sentences), or null. */
export function shareBlockReason(
	v: Pick<VersionStudio, 'items' | 'uploading' | 'share_blocked'>,
	ctx: Pick<VersionContext, 'archived' | 'milestoneKind'>
): string | null {
	if (ctx.archived) return 'This project is archived, so nothing can be shared.';
	if (ctx.milestoneKind === 'internal') return "Versions on an internal milestone can't be shared with the client.";
	if (v.share_blocked === 'review_approved') return 'The client approved this review. Reopen the review on the project page before sharing another version.';
	// Whoever sends it, from whichever browser (critique M2; the server refuses it too).
	if (v.uploading?.length) return `${uploaderNames(v.uploading)} ${v.uploading.length === 1 ? 'is' : 'are'} still sending files to this draft.`.replace(/^./, (c) => c.toUpperCase());
	if (v.items.length === 0) return 'Add at least one file before sharing.';
	const waiting = v.items.filter((i) => i.file.status !== 'ready');
	if (waiting.length === 0) return null;
	const failed = waiting.filter((i) => isSettled(i.file.status));
	if (failed.length > 0) {
		return `${plural(failed.length, 'file')} could not be prepared (${names(failed)}). Replace ${failed.length === 1 ? 'it' : 'them'} before sharing.`;
	}
	return `Wait until every file is ready: ${plural(waiting.length, 'file')} still processing (${names(waiting)}).`;
}

function names(items: Pick<ItemStudio, 'slot_name'>[]): string {
	return items.map((i) => i.slot_name).join(', ');
}

export function plural(n: number, word: string): string {
	return `${n} ${word}${n === 1 ? '' : 's'}`;
}

export interface CarryCandidate {
	slotId: string;
	slotName: string;
	fromVersionId: string;
	fromTitle: string;
}

/**
 * Slots an earlier version of the same milestone holds and this one does not: each can be
 * carried over (the same file, no re-upload), from the newest earlier version that has it.
 */
export function carryCandidates(v: VersionStudio, all: VersionStudio[]): CarryCandidate[] {
	const have = new Set(v.items.map((i) => i.slot_id));
	const earlier = all
		.filter((o) => o.milestone_id === v.milestone_id && o.kind === v.kind && o.number < v.number)
		.sort((a, b) => b.number - a.number);
	const out: CarryCandidate[] = [];
	for (const o of earlier) {
		for (const item of o.items) {
			if (have.has(item.slot_id)) continue;
			have.add(item.slot_id);
			out.push({ slotId: item.slot_id, slotName: item.slot_name, fromVersionId: o.id, fromTitle: listTitle(o) });
		}
	}
	return out;
}

/** Group versions under their milestones, in milestone order, newest version first. */
export function groupByMilestone<M extends { id: string; position: number }, V extends { milestone_id: string }>(
	milestones: M[],
	versions: V[],
	order: (a: V, b: V) => number
): { milestone: M; versions: V[] }[] {
	return [...milestones]
		.sort((a, b) => a.position - b.position)
		.map((milestone) => ({
			milestone,
			versions: versions.filter((v) => v.milestone_id === milestone.id).sort(order)
		}));
}

/** The newest version shown to the client (by when it was shared), or null. */
export function latestShared<V extends { kind: string; shared_at?: string | null; client_number?: number | null }>(versions: V[]): V | null {
	let best: V | null = null;
	for (const v of versions) {
		if (v.kind !== 'review' || !v.shared_at) continue;
		const later = best ? Date.parse(v.shared_at) - Date.parse(best.shared_at!) : 1;
		// Shared within the same second: the higher number is the newer one.
		if (later > 0 || (later === 0 && (v.client_number ?? 0) > (best!.client_number ?? 0))) best = v;
	}
	return best;
}

/** Whether a studio file is an EXR (the only kind with a colour view to choose on re-process). */
export function isExr(f: Pick<FileStudio, 'original_name'>): boolean {
	return /\.exr$/i.test(f.original_name);
}

/** The capability set for one project, as the server decides it (`domain::can`): on a project the
 *  person is on, that membership's own rights (a guest holds a freelancer's, and only the project's
 *  Lead holds `version.share`, D1 and D2); else their role's, which is what a role reaching every
 *  project holds on each (audit 23 Dec, round 2, 3.3). `project` null or empty: the role's. */
export function projectCaps(me: { studio_caps?: string[]; project_caps?: Record<string, string[]> } | null | undefined, project: string | null | undefined): Set<string> {
	const own = project ? me?.project_caps?.[project] : undefined;
	return new Set<string>(own ?? me?.studio_caps ?? []);
}

/** "Draft 2" until the version is shared; then the number the client reads, "Version 1". */
export function listTitle(v: Pick<VersionStudio, 'number' | 'client_number' | 'kind' | 'ever_shared' | 'released_at'>): string {
	if (v.kind === 'final') return `Final ${v.number}`;
	if (v.client_number) return `Version ${v.client_number}`;
	return `Draft ${v.number}`;
}

/** Where a version stands for the studio, for a Status: draft, preparing, failed, with the client, released. */
export function versionStanding(
	v: Pick<VersionStudio, 'visibility' | 'released_at' | 'kind' | 'items' | 'uploading' | 'share_pending'>
): { kind: 'not_started' | 'in_progress' | 'with_client' | 'done' | 'at_risk'; text: string } {
	if (v.released_at) return { kind: 'done', text: 'Delivered' };
	if (v.share_pending) return { kind: 'in_progress', text: 'Going to the client' };
	if (v.uploading?.length) return { kind: 'in_progress', text: 'Files arriving' };
	const failed = v.items.filter((i) => i.file.status !== 'ready' && isSettled(i.file.status)).length;
	if (failed > 0) return { kind: 'at_risk', text: failed === 1 ? 'A file failed' : `${failed} files failed` };
	const preparing = v.items.filter((i) => !isSettled(i.file.status)).length;
	if (preparing > 0) return { kind: 'in_progress', text: preparing === 1 ? 'Preparing a file' : `Preparing ${preparing} files` };
	if (v.visibility === 'shared') return { kind: 'with_client', text: 'With the client' };
	return { kind: 'not_started', text: 'Draft' };
}

/** An artist sees the milestones they work on first (their own, whole or by task), the rest after, each in plan order. */
export function mineFirst<
	G extends { milestone: { assignees?: { user_id: string }[] | null; tasks?: { assignee?: { user_id: string } | null }[] | null } }
>(groups: G[], me: string): G[] {
	const mine = (g: G) =>
		(g.milestone.assignees ?? []).some((p) => p.user_id === me) || (g.milestone.tasks ?? []).some((t) => t.assignee?.user_id === me);
	return [...groups.filter(mine), ...groups.filter((g) => !mine(g))];
}
