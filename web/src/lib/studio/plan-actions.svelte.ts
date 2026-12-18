/**
 * What can be done to a milestone besides its fields: move it, remove it, ask the client for a
 * change, withdraw the question, reopen its review, take back a share. The plan's rows ("…") and
 * the side panel use the same ones; `message` is the refusal of the last one, shown above the rows.
 */
import { sendJson } from '$lib/api/client';
import { addYears, rowDay } from '$lib/format';
import { askAccessEnds, withConsent } from '$lib/project/access-ends';
import type { ChangeKind, DateChange, StudioMilestone } from '$lib/project/types';
import { UNDO_MESSAGES } from '$lib/review/share-rules';
import type { Subject } from '$lib/said/said';
import type { StudioProjectData } from '$lib/server/studio-project';
import { confirmAction } from '$lib/ui/confirm.svelte';
import { moveEntries } from '$lib/ui/menu-order';
import { messageOf, type Mutator } from '$lib/ui/mutate.svelte';
import type { MenuEntry } from '$lib/ui/types';
import type { NewDate } from './NewDateDialog.svelte';
import { askPlanChange } from './plan-change';

export function createPlanActions(p: {
	data: () => StudioProjectData;
	mutator: Mutator;
	/** Opens "Record the client's answer" on this. */
	onsaid: (about: Subject) => void;
	onremoved: (id: string) => void;
}) {
	let message = $state('');
	let newDate = $state<NewDate | null>(null);
	let reopening = $state<StudioMilestone | null>(null);

	const { mutator } = p;
	const d = $derived(p.data());
	const base = $derived(`/api/projects/${d.id}`);
	const project = $derived(d.overview.project);
	const status = $derived(d.plan.plan_status);
	const has = (cap: string) => d.can.includes(cap);
	const open = $derived(!project.archived && !d.previewing);
	const canEdit = $derived(open && has('milestone.edit'));
	const canRequest = $derived(open && has('date_change.request'));
	const canRecord = $derived(open && has('client_decision.record'));
	const byDate = $derived(project.milestone_order === 'date');

	const pendingOf = (m: StudioMilestone): DateChange | undefined => d.dateChanges.find((c) => c.status === 'pending' && c.milestone_id === m.id);
	const canReopen = (m: StudioMilestone) => open && has('version.share') && m.kind === 'review' && m.status === 'done';

	async function move(m: StudioMilestone, by: -1 | 1) {
		if (mutator.busy) return;
		const ids = d.milestones.map((x) => x.id);
		const from = ids.indexOf(m.id);
		const to = from + by;
		if (to < 0 || to >= ids.length) return;
		const before = [...ids];
		// Moving a client milestone changes what a sent plan shows (the API withdraws it).
		const asks = { what: 'move' as const, shown: [m, d.milestones[to]].some((x) => x.kind !== 'internal') };
		const withdraws = status === 'sent' && asks.shown;
		if (!(await askPlanChange(status, asks))) return;
		[ids[from], ids[to]] = [ids[to], ids[from]];
		const reorder = (list: string[]) => sendJson(fetch, 'POST', `${base}/milestones/reorder`, { ids: list });
		message = '';
		const result = await mutator.run(() => reorder(ids), { done: 'Order saved.', undo: withdraws ? undefined : () => reorder(before) });
		message = messageOf(result, { confirmed: withdraws });
	}

	async function remove(m: StudioMilestone) {
		if (mutator.busy) return;
		const facing = m.kind !== 'internal';
		const tasks = (m.tasks ?? []).length;
		const ok = await confirmAction({
			title: `Remove “${m.name}”?`,
			body:
				facing && status === 'confirmed'
					? 'The client agreed this plan. Removing a client milestone reopens it: you then send the plan to them again to confirm.'
					: facing && status === 'sent'
						? 'The plan sent to the client changes, so it goes back to Draft and needs sending again.'
						: tasks > 0
							? `Its ${tasks} ${tasks === 1 ? 'task is' : 'tasks are'} removed too. This can't be undone.`
							: "This can't be undone.",
			confirmLabel: 'Remove milestone',
			danger: true
		});
		if (!ok) return;
		const call = (accept: boolean) =>
			mutator.run(() => sendJson(fetch, 'DELETE', withConsent(`${base}/milestones/${m.id}`, accept)), {
				done: 'Milestone removed.',
				onOk: () => p.onremoved(m.id)
			});
		message = '';
		let result = await call(false);
		const agreed = await askAccessEnds(result);
		if (agreed === false) return;
		if (agreed) result = await call(true);
		message = messageOf(result, { confirmed: true });
	}

	/** An agreed date or milestone changes only with the client's yes: one question to them. */
	function request(m: StudioMilestone, kind: ChangeKind = 'move', to?: string) {
		if (!m.agreed_date) return;
		const today = d.overview.today;
		if (pendingOf(m)) {
			message = `${m.name}: a change waits for the client already. Record their answer or withdraw it first.`;
			return;
		}
		if (status === 'sent') {
			message = `${m.name}: the plan is with the client. You can ask for a change once they confirm it.`;
			return;
		}
		if (!canRequest) {
			message = `${m.name}: ${rowDay(m.agreed_date, today)} is agreed with the client. Someone who may ask them has to move it.`;
			return;
		}
		message = '';
		newDate = {
			projectId: d.id,
			milestoneId: m.id,
			name: m.name,
			agreed: m.agreed_date,
			kind,
			to,
			min: project.created_on ? addYears(project.created_on, -1) : undefined,
			nobodyCanAnswer: !!d.projectPeople && !d.projectPeople.has_confirmer
		};
	}

	async function withdraw(c: DateChange) {
		if (mutator.busy) return;
		const today = d.overview.today;
		const ok = await confirmAction({
			title: 'Withdraw this request?',
			body:
				c.kind === 'move'
					? `${c.milestone_name}: the request to move ${rowDay(c.from_date, today)} to ${rowDay(c.to_date, today)} is cancelled and the agreed date stays.`
					: `${c.milestone_name}: the request to ${c.kind === 'remove' ? 'remove it' : 'make it internal'} is cancelled and it stays as agreed.`,
			confirmLabel: 'Withdraw request',
			danger: true
		});
		if (!ok) return;
		message = messageOf(await mutator.run(() => sendJson(fetch, 'POST', `/api/date-changes/${c.id}/withdraw`), { done: 'Request withdrawn.' }), {
			confirmed: true
		});
	}

	async function undoShare(vid: string) {
		if (mutator.busy) return;
		message = '';
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `${base}/versions/${encodeURIComponent(vid)}/share`), {
			messages: UNDO_MESSAGES,
			done: 'Not shared. The client saw nothing.'
		});
		message = messageOf(result, { confirmed: true });
	}

	/** A row's "…": what its fields and buttons do not already offer. `addVersion`: its work has not started. */
	function menuOf(m: StudioMilestone, o: { open?: () => void; addVersion?: () => void } = {}): MenuEntry[] {
		const pending = pendingOf(m);
		const ask = !!m.agreed_date && canRequest && !pending && status !== 'sent';
		return [
			...(o.open ? [{ label: 'Tasks and details', onselect: o.open }] : []),
			...(o.addVersion ? [{ label: 'Add a version', onselect: o.addVersion }] : []),
			...(canEdit && !byDate ? moveEntries(d.milestones.indexOf(m), d.milestones.length, (by) => void move(m, by)) : []),
			...(ask ? [{ label: 'Ask for a new date', onselect: () => request(m) }] : []),
			...(ask && canEdit && m.kind !== 'delivery' && m.status !== 'done'
				? [
						{ label: 'Ask to make it internal', onselect: () => request(m, 'make_internal') },
						{ label: 'Ask to remove it', onselect: () => request(m, 'remove') }
					]
				: []),
			...(pending && canRecord ? [{ label: "Record the client's answer", onselect: () => p.onsaid({ kind: 'date', id: pending.id }) }] : []),
			...(pending && canRequest ? [{ label: 'Withdraw request', onselect: () => void withdraw(pending) }] : []),
			...(canReopen(m) ? [{ label: 'Reopen review', onselect: () => void (reopening = m) }] : []),
			...(canEdit && m.kind !== 'delivery' && !m.agreed_date ? [{ label: 'Remove', danger: true, onselect: () => void remove(m) }] : [])
		];
	}

	return {
		pendingOf,
		canReopen,
		remove,
		request,
		withdraw,
		undoShare,
		menuOf,
		get message() {
			return message;
		},
		set message(text: string) {
			message = text;
		},
		get newDate() {
			return newDate;
		},
		set newDate(v: NewDate | null) {
			newDate = v;
		},
		get reopening() {
			return reopening;
		},
		set reopening(m: StudioMilestone | null) {
			reopening = m;
		}
	};
}
export type PlanActions = ReturnType<typeof createPlanActions>;
