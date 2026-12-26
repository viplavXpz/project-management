<script lang="ts">
	/**
	 * The parked list (design §9.1): select some or all, then "Bring back to…" (their own rep or
	 * another, tries reset, on tomorrow's list) or close them with one of the team's own closed
	 * statuses (UX review 7.9; the status is the reason, D3). Each row says the last outcome, the
	 * last note and why it was parked (7.5).
	 */
	import { dayAt } from '$lib/format';
	import { onMount } from 'svelte';
	import { loadStatuses } from '../people/statuses';
	import { invalidate } from '$app/navigation';
	import { api, postJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import OnboardFor from '../lead/OnboardFor.svelte';
	import { ONBOARD_TEXT, parkedCloseChoice } from '../lead/onboard';
	import { PEOPLE_MESSAGES } from '../people/messages';
	import { giveAnyway, otherMarketAsked } from '../other-market';
	import { repWithMarket } from '../market';
	import { closedOptions, parkedWhy } from './closed';
	import type { ParkedItem, RepView } from './types';

	let { items, nextCursor, reps, paged = false }: {
		items: ParkedItem[];
		nextCursor: string | null;
		reps: RepView[];
		paged?: boolean;
	} = $props();

	let picked = $state<string[]>([]);
	let to = $state('');
	// No status is chosen beforehand: closing is permanent for the lead, so it is a choice.
	let closeAs = $state('');
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

	// The team's own closed statuses, as named in Settings > Statuses, hidden ones left out.
	let closing = $state<{ value: string; label: string }[]>([]);
	onMount(() => {
		void loadStatuses(fetch)
			.then((s) => (closing = closedOptions(s.statuses)))
			.catch(() => {});
	});

	const all = $derived(items.length > 0 && picked.length === items.length);
	const none = $derived(picked.length === 0);

	function toggleAll(on: boolean) {
		picked = on ? items.map((i) => i.person_id) : [];
	}
	function toggle(id: string, on: boolean) {
		picked = on ? [...picked, id] : picked.filter((p) => p !== id);
	}
	const plural = (n: number) => (n === 1 ? '1 lead' : `${n} leads`);

	async function bringBack() {
		if (none) return;
		const body = { person_ids: picked, to: to || null };
		const name = reps.find((r) => r.user_id === to)?.name;
		const send = (otherMarketOk: boolean) =>
			mutator.run<{ count: number }>(() => postJson(fetch, '/api/sales/parked/bring-back', { ...body, ...(otherMarketOk ? { other_market_ok: true } : {}) }), {
				done: (d) => `${plural(d?.count ?? 0)} back on ${name ? `${name}'s` : 'their'} list tomorrow`,
				invalidate: false,
				onOk: async () => {
					picked = [];
					await invalidate('app:sales_today');
				}
			});
		let result = await send(false);
		// An SDR of the other market (or none yet): the server's question, then again with the yes.
		const question = result.status === 'error' ? await otherMarketAsked(result.res) : null;
		if (question) {
			message = '';
			if (!(await giveAnyway(question))) return;
			result = await send(true);
		}
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}

	// "Company onboarded" onboards the lead's company instead (review P4).
	let onboarding = $state<string | null>(null);
	async function onboardPicked() {
		const choice = parkedCloseChoice(closeAs, picked.length);
		if (choice === 'one_at_a_time') {
			message = ONBOARD_TEXT.one_at_a_time;
			attempt++;
			return;
		}
		try {
			const res = await api(fetch, `/api/sales/people/${picked[0]}`);
			const person = res.ok ? ((await res.json()) as { company_id?: string | null }) : null;
			if (!person) throw new Error(String(res.status));
			if (!person.company_id) {
				message = ONBOARD_TEXT.no_company;
				attempt++;
				return;
			}
			message = '';
			onboarding = person.company_id;
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
			attempt++;
		}
	}

	async function close() {
		if (none || !closeAs) return;
		if (parkedCloseChoice(closeAs, picked.length) !== 'close') return onboardPicked();
		const label = closing.find((s) => s.value === closeAs)?.label ?? closeAs;
		const ok = await confirmAction({
			title: `Close ${plural(picked.length)} as ${label}?`,
			body: `“${label}” is recorded as the reason. They leave the calling lists. You can still find them under People.`,
			confirmLabel: `Close ${plural(picked.length)}`,
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run<{ count: number }>(
			() => postJson(fetch, '/api/sales/parked/close', { person_ids: picked, status: closeAs }),
			{
				done: (d) => `${plural(d?.count ?? 0)} closed as ${label}`,
				invalidate: false,
				messages: { onboard_instead: PEOPLE_MESSAGES.onboard_instead },
				onOk: async () => {
					picked = [];
					await invalidate('app:sales_today');
				}
			}
		);
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}

	// The newest note of the lead, when the server gives it (a field added for this page).
	const noteOf = (i: ParkedItem) => (i as ParkedItem & { last_note?: string | null }).last_note ?? '';
	const rowDetail = (i: ParkedItem) => [i.company_name, `Rep: ${i.owner_name ?? 'nobody'}`].filter(Boolean).join(' · ');
	const when = (iso: string) => dayAt(iso);
	const closeWhy = $derived(none ? 'Select leads to bring them back or close them.' : !closeAs ? 'Choose a closed status: it is recorded as the reason.' : '');
</script>

<FormMessage {message} {attempt} />

<OnboardFor
	bind:companyId={onboarding}
	ondone={async () => {
		picked = [];
		await invalidate('app:sales_today');
	}}
/>

{#if items.length === 0}
	<EmptyState line={paged ? 'No more parked leads.' : 'No parked leads. Leads land here when their tries run out.'} testid="parked-empty" />
{:else}
	<!-- One row, bottom-aligned (UI audit 23 Dec): the selection and why the buttons are greyed at
	     the left, the two actions at the right, each label above its control. Stacks on a phone. -->
	<div class="bar" role="group" aria-label="With the selected leads">
		<div class="who">
			<label class="check">
				<input type="checkbox" checked={all} onchange={(e) => toggleAll(e.currentTarget.checked)} data-testid="parked-all" />
				Select all
			</label>
			{#if !none}<span class="count" aria-live="polite">{plural(picked.length)} selected</span>{/if}
			<!-- Always taking its place: the controls must not move when the first lead is ticked. -->
			<p class="why" id="parked-picked" aria-hidden={closeWhy ? undefined : 'true'} class:spent={!closeWhy}>{closeWhy || 'Ready.'}</p>
		</div>
		<div class="act" data-none={none ? 'true' : undefined}>
			<div class="pick">
				<label for="parked-to">Bring back to</label>
				<div class="with">
					<Select id="parked-to" bind:value={to} options={[{ value: '', label: 'Their own rep' }, ...reps.map((r) => ({ value: r.user_id, label: repWithMarket(r) }))]} testid="parked-to" />
					<button type="button" class="btn" aria-disabled={none ? 'true' : undefined} aria-describedby={none ? 'parked-picked' : undefined} onclick={bringBack} data-testid="parked-bring-back">Bring back</button>
				</div>
			</div>
			<div class="pick">
				<label for="parked-close-as">Close as</label>
				<div class="with">
					<Select id="parked-close-as" bind:value={closeAs} placeholder="Choose a closed status" options={closing} testid="parked-close-as" />
					<button type="button" class="btn quiet" aria-disabled={none || !closeAs ? 'true' : undefined} aria-describedby={none || !closeAs ? 'parked-picked' : undefined} onclick={close} data-testid="parked-close">Close leads</button>
				</div>
			</div>
		</div>
	</div>

	<List
		label="Parked leads"
		count={items.length}
		columns={{ lead: true, name: 'Lead', detail: 'Company and rep', next: 'Last outcome, note and why parked', status: 'Tries used', date: 'Parked on', statusWidth: '6rem', dateWidth: '9rem' }}
		testid="parked-table"
	>
		{#each items as i (i.person_id)}
			<ListRow
				name={i.name}
				href="/sales/people/{i.person_id}"
				detail={rowDetail(i)}
				date={when(i.parked_at)}
				statusWidth="6rem"
				dateWidth="9rem"
				testid="parked-row"
			>
				{#snippet next()}
					<span class="outcome">
						<span class="last" title={noteOf(i) || undefined}><strong>{i.status_label}</strong><span class="note">{' · '}{noteOf(i) || 'No note'}</span></span>
						<span class="why-parked" data-testid="parked-why">{parkedWhy(i.tries, i.last_try_at)}</span>
					</span>
				{/snippet}
				{#snippet status()}<span class="num"><span class="what">{'Tries used: '}</span>{i.tries}</span>{/snippet}
				{#snippet lead()}
					<input
						type="checkbox"
						aria-label="Select {i.name}"
						checked={picked.includes(i.person_id)}
						onchange={(e) => toggle(i.person_id, e.currentTarget.checked)}
					/>
				{/snippet}
			</ListRow>
		{/each}
	</List>
	{#if nextCursor}
		<p class="more"><a href="?cursor={encodeURIComponent(nextCursor)}">Next page</a></p>
	{/if}
{/if}

<style>
	/* Greyed, both buttons look the same: the kit's grey fill (round 4, ui no. 18: "Bring back" was
	   filled and "Close leads" outlined). */
	.btn.quiet[aria-disabled='true'] {
		opacity: 1;
		background: var(--surface-3);
		color: var(--text-2);
		border-color: var(--border);
	}
	/* One line from tablet up: the selection at the left, the two actions at the right, each label
	   above its control. Stacks on a phone. */
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		justify-content: space-between;
		gap: var(--space-3) var(--space-5);
		margin-bottom: var(--space-4);
	}
	/* The height of the controls beside it, so the three sit on one line. */
	.who {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-4);
		min-height: var(--hit);
		min-width: 0;
	}
	.act {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-3) var(--space-5);
	}
	.pick {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.pick label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.with {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.count {
		color: var(--text-2);
	}
	.with .btn {
		white-space: nowrap;
	}
	.outcome {
		display: grid;
		gap: 2px;
		min-width: 0;
	}
	.why-parked {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.last {
		display: block;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.note,
	.what {
		color: var(--text-2);
	}
	@media (min-width: 768px) {
		.what {
			display: none;
		}
	}
	.why {
		margin: 0;
		color: var(--text-2);
	}
	/* Once a lead is ticked the sentence has done its work: it keeps its line (the list below
	   does not move up) and is not shown or read. */
	.why.spent {
		visibility: hidden;
	}
	@media (max-width: 767px) {
		.bar,
		.act,
		.who {
			align-items: stretch;
			flex-direction: column;
		}
		.who {
			flex-direction: row;
			align-items: center;
		}
		/* Nothing ticked: the two actions are not drawn (the list comes first); ticked, they stick
		   to the foot above the bottom bar. */
		.act[data-none='true'] {
			display: none;
		}
		.act:not([data-none]) {
			position: sticky;
			bottom: var(--page-bottom);
			z-index: var(--z-sticky);
			padding: var(--space-3) 0;
			background: var(--bg);
			border-top: 1px solid var(--border);
		}
		.with {
			flex-wrap: wrap;
		}
	}
	.more {
		margin-top: var(--space-4);
	}
</style>
