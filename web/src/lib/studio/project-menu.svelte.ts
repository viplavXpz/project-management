/**
 * The "…" of a project: the same list on every one of its pages, made here and nowhere else. Rare
 * things only: hold and resume, the order of the milestones, sending the plan again, the archive, and
 * (until the plan was sent) recording an answer the client gave outside the portal. Settings, rounds
 * and delays are on the overview itself.
 */
import { goto } from '$app/navigation';
import { sendJson } from '$lib/api/client';
import type { StudioHead } from '$lib/project/head';
import { confirmAction } from '$lib/ui/confirm.svelte';
import { messageOf, type Mutator } from '$lib/ui/mutate.svelte';
import type { MenuEntry } from '$lib/ui/types';
import { askPlanChange } from './plan-change';
import { sendPlan } from './send-plan';

/** Who may change something in the overview's Settings. The "…" lists Client delays and Review
 *  rounds for everyone else, on every page of the project. */
export const seesSettings = (can: (cap: string) => boolean): boolean => ['project.edit', 'version.share', 'watermark.manage'].some(can);

/** Who sees the Settings part on the overview: everyone on the project, read-only unless they may
 *  change something in it (round 7, 5.5). The round limit, who shares and whether QC is asked
 *  explain why an artist has no Share button and why a check is asked; changing them stays the
 *  Lead's (B16). */
export const showsSettings = (can: (cap: string) => boolean): boolean => can('project.view') || seesSettings(can);

/** "Record the client's answer" stands in the header once the client was sent a plan; before, in "…". */
export const recordsInHeader = (head: Pick<StudioHead, 'planEverSent' | 'planStatus'>): boolean => head.planEverSent || head.planStatus !== 'draft';

export function createProjectMenu(p: {
	id: () => string;
	head: () => StudioHead;
	can: (cap: string) => boolean;
	previewing: () => boolean;
	mutator: Mutator;
	/** Opens "Record the client's answer" on this page. */
	onsaid: () => void;
	/** On the overview these open in place; elsewhere the item leads there. */
	onhold?: () => void;
	onresume?: () => void;
	onpanel?: (key: 'rounds' | 'delays') => void;
}) {
	let message = $state('');
	const { mutator, can } = p;
	const project = $derived(p.head().project);
	const base = $derived(`/api/projects/${encodeURIComponent(p.id())}`);
	const overview = $derived(`/projects/${encodeURIComponent(p.id())}`);
	const byDate = $derived(project.milestone_order === 'date');

	async function setOrder(order: 'date' | 'manual') {
		if (mutator.busy) return;
		if (order === 'date' && !(await askPlanChange(p.head().planStatus, { what: 'move', shown: true }))) return;
		message = '';
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `${base}/milestones/order`, { order }), {
			done: order === 'date' ? 'Milestones now follow their start dates.' : 'You can now move milestones by hand.'
		});
		message = messageOf(result, { confirmed: order === 'date' });
	}

	async function archive() {
		if (mutator.busy) return;
		const put = (on: boolean) => sendJson(fetch, 'POST', `${base}/${on ? 'archive' : 'unarchive'}`);
		message = '';
		if (project.archived) {
			message = messageOf(await mutator.run(() => put(false), { done: 'Project restored to the list.' }));
			return;
		}
		const ok = await confirmAction({
			title: `Archive ${project.name}?`,
			body: 'It leaves the projects list (you can still open it and bring it back later). Nothing is deleted.',
			confirmLabel: 'Archive project'
		});
		if (!ok) return;
		const result = await mutator.run(() => put(true), { done: 'Project archived.', undo: () => put(false), invalidate: false, onOk: () => goto('/') });
		message = messageOf(result, { confirmed: true });
	}

	async function sendAgain() {
		message = '';
		const out = await sendPlan({ projectId: p.id(), mutator, canInvite: can('client.invite'), canRecord: can('client_decision.record'), again: true });
		message = out.message;
	}

	const items = $derived.by<MenuEntry[]>(() => {
		if (p.previewing()) return [];
		const open = !project.archived;
		const settings = seesSettings(can);
		const panel = (key: 'rounds' | 'delays', label: string): MenuEntry =>
			p.onpanel ? { label, onselect: () => p.onpanel!(key) } : { label, href: `${overview}?open=${key}` };
		return [
			...(open && can('project.edit')
				? project.on_hold
					? [{ label: 'Resume the project…', ...(p.onresume ? { onselect: p.onresume } : { href: `${overview}#resume` }) }]
					: project.stage !== 'delivered'
						? [{ label: 'Put the project on hold', ...(p.onhold ? { onselect: p.onhold } : { href: `${overview}#hold` }) }]
						: []
				: []),
			...(open && can('client_decision.record') && !recordsInHeader(p.head()) ? [{ label: "Record the client's answer", onselect: p.onsaid }] : []),
			...(open && p.head().planStatus === 'sent' && can('plan.send') ? [{ label: 'Send the plan again', onselect: () => void sendAgain() }] : []),
			...(open && can('milestone.edit') && p.head().milestoneCount > 1
				? [{ label: byDate ? 'Order milestones by hand' : 'Order milestones by start date', onselect: () => void setOrder(byDate ? 'manual' : 'date') }]
				: []),
			// For a reader without the Settings part, which has these.
			...(settings ? [] : [...(can('delay_flag.view') ? [panel('delays', 'Client delays')] : []), panel('rounds', 'Review rounds')]),
			...(can('project.archive') ? [{ label: project.archived ? 'Bring back from the archive' : 'Archive project', onselect: () => void archive() }] : [])
		];
	});

	return {
		get items() {
			return items;
		},
		get message() {
			return message;
		},
		archive: () => void archive()
	};
}
