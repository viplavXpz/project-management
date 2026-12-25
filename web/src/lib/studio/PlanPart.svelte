<!--
	The plan on the project page: its state with the client, the note to them, and the milestones,
	each edited in its own row as on Create (`PlanRow`). Finished ones are folded while work goes on.
	"Give all to…" puts one person on every open milestone; "Add milestone" opens an empty row.

	The page calls `assign(id)` and `setDates(id)` from its "Now" list, and `startEditing()` for the
	old "Edit the plan" links.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { page } from '$app/state';
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { formatInstant, rowDay } from '$lib/format';
	import { askAccessEnds } from '$lib/project/access-ends';
	import { viaPhrase } from '$lib/project/history';
	import { personHint } from '$lib/project/person-hint';
	import type { StudioMilestone } from '$lib/project/types';
	import { shareClock } from '$lib/review/share-clock.svelte';
	import { stillGoing } from '$lib/review/share-rules';
	import type { StudioProjectData } from '$lib/server/studio-project';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import PickList from '$lib/ui/PickList.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { PLUS, type StatusKind } from '$lib/ui/icons';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { createQueue } from '$lib/ui/queue';
	import { usePhone } from '$lib/ui/width.svelte';
	import { givable, giveAllBody, undoBody } from './give-all';
	import type { Row } from './milestones';
	import NewMilestoneRow from './NewMilestoneRow.svelte';
	import type { PlanActions } from './plan-actions.svelte';
	import PlanRow from './PlanRow.svelte';

	let { data, actions, ready, openId, dirty = $bindable(false), typed = $bindable(false), onopen, onnote }: {
		data: StudioProjectData;
		actions: PlanActions;
		/** The page runs: buttons work. */
		ready: boolean;
		/** The milestone open in the side panel. */
		openId: string | null;
		/** A new milestone has something typed. */
		dirty?: boolean;
		/** A milestone's name holds text that is not saved yet. */
		typed?: boolean;
		onopen: (id: string) => void;
		/** Opens the note to the client. */
		onnote: () => void;
	} = $props();

	const mutator = useMutator();
	const screen = usePhone();
	const clock = shareClock();
	const queue = createQueue();
	const id = $derived(data.id);
	const overview = $derived(data.overview);
	const project = $derived(overview.project);
	const plan = $derived(data.plan);
	const milestones = $derived(data.milestones);
	const today = $derived(overview.today);
	const client = $derived(project.client_company_name);
	const has = (cap: string) => data.can.includes(cap);
	const open = $derived(!project.archived && !data.previewing);
	const canEdit = $derived(open && has('milestone.edit'));
	const canAssign = $derived(open && has('task.assign'));
	const canNote = $derived(open && has('studio_note.post'));
	const rowsById = $derived(new Map(overview.milestones.map((r) => [r.id, r])));
	const rowOf = (m: StudioMilestone): Row => rowsById.get(m.id) ?? ({ ...m } as unknown as Row);

	/** A freelancer adds versions to her own work only (the server's rule). */
	const me = $derived<string>(page.data.me?.user_id ?? '');
	const freelancer = $derived(!!page.data.me?.access_ends_on);
	const mayAdd = (r: Row) => open && has('version.upload') && (!freelancer || (r.people ?? []).some((x) => x.user_id === me));
	const canView = $derived(has('version.view_internal') || has('version.view_shared'));

	// ---- where the plan stands with the client: a word in a pill, and the sentence it begins
	const stands = $derived.by<{ kind: StatusKind; word: string; rest: string }>(() => {
		const s = plan.snapshot;
		if (plan.plan_status === 'draft') {
			// Someone who may not send it (a freelancer) is not told to (UI audit 23 Dec, 40).
			if (!plan.ever_sent) return { kind: 'not_started', word: 'Not sent', rest: `${client} sees nothing until ${has('plan.send') ? 'you send' : 'the studio sends'} it` };
			return {
				kind: 'at_risk',
				word: 'Changed',
				rest: project.plan_update === 'not_sent' ? 'and not sent. The client still sees the plan they confirmed' : 'after it was sent. Send it again so the client can confirm it'
			};
		}
		if (plan.plan_status === 'sent') return { kind: 'with_client', word: 'Sent', rest: `${s ? `${formatInstant(s.sent_at)}, ` : ''}waiting for ${client} to confirm` };
		if (s?.on_behalf) return { kind: 'done', word: 'Confirmed', rest: `${viaPhrase(s.on_behalf.via)}, ${rowDay(s.on_behalf.agreed_on, today)}. Recorded by ${s.on_behalf.recorded_by.name}` };
		return { kind: 'done', word: 'Confirmed', rest: `${s?.confirmed_by ? `by ${s.confirmed_by.name}` : ''}${s?.confirmed_at ? `${s?.confirmed_by ? ', ' : ''}${formatInstant(s.confirmed_at)}` : ''}` };
	});

	// ---- the rows
	const finished = $derived(milestones.filter((m) => m.status === 'done'));
	const allDone = $derived(milestones.length > 0 && finished.length === milestones.length);
	let unfolded = $state(false);
	const showFinished = $derived(unfolded || allDone);
	/** While a name is being typed no row changes its place (a colleague's dates can re-sort the plan):
	 *  moving the row would take the field away from under the keyboard. */
	let typingOrder = $state<string[] | null>(null);
	const live = $derived.by(() => {
		const list = milestones.filter((m) => m.status !== 'done');
		if (!typingOrder) return list;
		const at = (m: StudioMilestone) => (typingOrder!.indexOf(m.id) + 1 || typingOrder!.length + 1) * 1000;
		return [...list].sort((a, b) => at(a) - at(b) || list.indexOf(a) - list.indexOf(b));
	});
	/** The rows whose name holds unsaved text. */
	let unsaved = $state<string[]>([]);
	$effect(() => {
		typed = unsaved.length > 0;
	});
	const isName = (e: FocusEvent) => (e.target as HTMLElement).matches?.('.name > input');

	const hasDelivery = $derived(milestones.some((m) => m.kind === 'delivery'));
	const byDate = $derived(project.milestone_order === 'date');
	/** Date order re-sorts a draft only (0111): a plan the client has keeps its order (round 3, 17). */
	const sortsByDate = $derived(byDate && plan.plan_status === 'draft');
	let adding = $state(false);
	let addButton = $state<HTMLButtonElement>();
	let list = $state<HTMLElement>();
	async function closeNew() {
		adding = false;
		dirty = false;
		await tick();
		addButton?.focus();
	}

	// A share's waiting time that has run out: read the page again until the share has gone.
	$effect(() => {
		const due = overview.milestones.some((r) => r.latest_version?.share_due_at && !stillGoing(r.latest_version.share_due_at, clock.now));
		if (!due) return;
		const t = setInterval(() => void invalidate('app:versions').catch(() => {}), 4000);
		return () => clearInterval(t);
	});

	// ---- "Give all to…"
	const toGive = $derived(canEdit && canAssign && data.people.length > 0 ? givable(milestones) : []);
	async function giveAll(userId: string) {
		const who = data.people.find((p) => p.user_id === userId);
		if (!who || mutator.busy) return;
		const before = milestones;
		const ok = await confirmAction({
			title: `Give ${toGive.length === 1 ? 'the open milestone' : `all ${toGive.length} open milestones`} to ${who.name}?`,
			body: `${who.name} takes the place of whoever is on them now. Milestones split into tasks keep the people of their tasks.`,
			confirmLabel: `Give all to ${who.name}`
		});
		if (!ok) return;
		const put = (body: object, accept = false) => sendJson(fetch, 'PUT', `/api/projects/${id}/plan/table`, { ...body, accept_access_ends: accept || undefined });
		const run = (accept: boolean) =>
			mutator.run(() => put(giveAllBody(before, userId), accept), {
				done: `All open milestones are ${who.name}’s.`,
				messages: { plan_changed: 'Someone else changed the plan meanwhile. Look at it, then try again.' },
				// Back to exactly who was there: an access that began with this press ends with it, unasked.
				undo: () => put(undoBody(before, userId), true)
			});
		actions.message = '';
		let result = await run(false);
		const agreed = await askAccessEnds(result);
		if (agreed === false) return;
		if (agreed) result = await run(true);
		actions.message = messageOf(result, { confirmed: true });
	}

	// ---- called by the page
	async function reach(mid: string, target: string): Promise<void> {
		if (finished.some((m) => m.id === mid)) unfolded = true;
		await tick();
		const row = document.getElementById(`milestone-${mid}`);
		const field = screen.phone ? null : row?.querySelector<HTMLElement>(target);
		if (!row || !field) return onopen(mid);
		row.scrollIntoView({ block: 'center' });
		field.focus({ preventScroll: true });
		if (field.tagName === 'BUTTON') field.click();
	}
	export const assign = (mid: string) => reach(mid, '.fields .who button');
	export const setDates = (mid: string) => reach(mid, '.fields .dates button');
	/** Every change of the rows has been answered. */
	export const settled = () => queue(async () => {});
	export async function startEditing() {
		await tick();
		document.getElementById('plan')?.scrollIntoView({ block: 'start' });
		(list?.querySelector<HTMLElement>('.fields .name > input') ?? document.querySelector<HTMLElement>('#plan h2'))?.focus({ preventScroll: true });
	}
	export async function show(mid: string) {
		if (finished.some((m) => m.id === mid)) unfolded = true;
		await tick();
		document.getElementById(`milestone-${mid}`)?.scrollIntoView({ block: 'center' });
	}
	export function add() {
		if (canEdit) adding = true;
	}
</script>

{#snippet rows(some: StudioMilestone[])}
	{#each some as m (m.id)}
		{@const r = rowOf(m)}
		<PlanRow
			milestone={m}
			row={r}
			projectId={id}
			{client}
			people={data.people}
			{today}
			planStatus={plan.plan_status}
			held={!!project.on_hold}
			now={clock.now}
			can={{ edit: canEdit, assign: canAssign, status: open && has('task.edit'), add: mayAdd(r), view: canView, undo: open }}
			phone={screen.phone}
			pending={actions.pendingOf(m)}
			{queue}
			selected={openId === m.id}
			menu={(o) => (data.previewing || project.archived ? [] : actions.menuOf(m, o))}
			onopen={() => onopen(m.id)}
			ontyped={(on) => (unsaved = on ? [...unsaved.filter((x) => x !== m.id), m.id] : unsaved.filter((x) => x !== m.id))}
			onlater={(to) => actions.request(m, 'move', to)}
			onundo={(vid) => void actions.undoShare(vid)}
		/>
	{/each}
{/snippet}

{#snippet give()}
	{#if toGive.length > 0}
		<PickList
			look="button"
			label="Give all to"
			name="Give all to… (every open milestone)"
			text="Give all to…"
			values={[]}
			options={data.people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined }))}
			disabled={!ready}
			onpick={(v) => void giveAll(v[0])}
		/>
	{/if}
{/snippet}

<section id="plan" aria-label="Plan">
	<div class="head">
		<h2 tabindex="-1">Plan</h2>
		<p class="state" data-testid="plan-status"><Status kind={stands.kind} text={stands.word} />{' '}<span>{stands.rest}</span></p>
		{#if !screen.phone}{@render give()}{/if}
	</div>
	<p class="dim note" data-testid="client-note">
		{#if project.studio_note}Note to the client: “{project.studio_note.body}”{:else}No note to the client.{/if}
		{#if canNote}
			<button type="button" class="btn text small" aria-label={project.studio_note ? 'Change the note to the client' : 'Write a note to the client'} onclick={onnote}
				>{project.studio_note ? 'Change the note' : 'Write a note to the client'}</button
			>
		{/if}
	</p>
	{#if plan.plan_status === 'confirmed' && plan.snapshot?.on_behalf}
		<p class="dim" data-testid="plan-record-note">Note for the record: “{plan.snapshot.on_behalf.note}”</p>
	{/if}
	<FormMessage message={actions.message} />

	{#if milestones.length === 0 && !adding}
		<EmptyState line="No milestones yet. The last one is the final delivery." />
	{:else}
		<div class="plan">
			<div class="columns" aria-hidden="true"><span>Milestone</span><span>Dates</span><span>People</span><span>Status</span><span></span></div>
			<!-- svelte-ignore a11y_no_redundant_roles -->
			<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
			<ul
				role="list"
				aria-label="Milestones"
				data-guide="milestones"
				bind:this={list}
				onfocusin={(e) => {
					if (isName(e) && !typingOrder) typingOrder = milestones.filter((m) => m.status !== 'done').map((m) => m.id);
				}}
				onfocusout={(e) => {
					if (isName(e)) typingOrder = null;
				}}
			>
				{#if finished.length > 0 && !allDone}
					<li class="fold">
						<button type="button" class="btn text small" aria-expanded={showFinished} onclick={() => (unfolded = !unfolded)}>{showFinished ? 'Hide' : 'Show'} {finished.length} finished</button>
					</li>
				{/if}
				{#if showFinished}{@render rows(finished)}{/if}
				{@render rows(live)}
				{#if adding}
					<NewMilestoneRow projectId={id} planStatus={plan.plan_status} {today} {hasDelivery} first={milestones.length === 0} bind:dirty onclose={closeNew} />
				{/if}
			</ul>
		</div>
	{/if}

	{#if canEdit}
		<div class="foot">
			<button type="button" class="btn quiet small" bind:this={addButton} disabled={!ready || adding} onclick={add}><Icon path={PLUS} size={18} />Add milestone</button>
			{#if screen.phone}{@render give()}{/if}
		</div>
		{#if milestones.length > 0}
			<p class="dim" data-testid="plan-order">
				{#if allDone}Every milestone is done. For more work, reopen a review from its “…”, or add a milestone.
				{:else}{byDate ? (sortsByDate ? 'Milestones follow their start dates, Final delivery last.' : 'New milestones are added at the end.') : 'In your own order: Move up and Move down are in each “…”.'}{screen.phone ? '' : ' Each change is saved as you make it, with Undo.'}{/if}
			</p>
		{/if}
		{#if !hasDelivery && milestones.length > 0}<p class="dim">The plan needs its final delivery before it can be sent.</p>{/if}
	{/if}
</section>

<style>
	section {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		container: plan / inline-size;
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	p {
		margin: 0;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		min-height: var(--hit-s);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	h2:focus {
		outline: none;
	}
	.state {
		flex: 1 1 20rem;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.state :global(.ui-pill) {
		vertical-align: middle;
		margin-right: var(--space-1);
	}
	.dim {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.note {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
		margin-top: calc(-1 * var(--space-2));
	}
	.plan {
		/* 21rem: a range over two years ("Mon 4 Jan 2027 to Tue 12 Jan 2027") fits its field (UI audit
		   23 Dec, 38); below 60rem the dates and people take a line of their own. */
		--plan-columns: minmax(0, 1fr) 21rem 12rem 10.5rem var(--hit-icon);
		min-width: 0;
	}
	.columns {
		display: grid;
		grid-template-columns: var(--plan-columns);
		gap: 0 var(--space-4);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.fold {
		padding: var(--space-1) 0;
		border-bottom: 1px solid var(--border);
	}
	/* Words in line with the words around them, not inset by the button's own padding. */
	.fold .btn {
		padding-inline: 0;
	}
	.note .btn {
		padding-inline: 0;
	}
	.foot {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	@container plan (max-width: 60rem) {
		.columns {
			display: none;
		}
		.plan {
			border-top: 1px solid var(--border);
		}
	}
	@media (max-width: 767px) {
		.state {
			flex-basis: 100%;
		}
	}
</style>
