<script lang="ts">
	/**
	 * The parked list (design §9.1): select some or all, then "Bring back to…" (their own rep or
	 * another, tries reset, on tomorrow's list) or "Close as…" a closed status.
	 */
	import { invalidate } from '$app/navigation';
	import { api, postJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import OnboardFor from '../lead/OnboardFor.svelte';
	import { ONBOARD_TEXT, parkedCloseChoice } from '../lead/onboard';
	import { PEOPLE_MESSAGES } from '../people/messages';
	import { CLOSED_STATUSES } from './closed';
	import type { ParkedItem, RepView } from './types';

	let { items, nextCursor, reps, paged = false }: {
		items: ParkedItem[];
		nextCursor: string | null;
		reps: RepView[];
		paged?: boolean;
	} = $props();

	let picked = $state<string[]>([]);
	let to = $state('');
	let closeAs = $state('NI');
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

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
		const result = await mutator.run<{ count: number }>(() => postJson(fetch, '/api/sales/parked/bring-back', body), {
			done: (d) => `${plural(d?.count ?? 0)} back on ${name ? `${name}'s` : 'their'} list tomorrow`,
			invalidate: false,
			onOk: async () => {
				picked = [];
				await invalidate('app:sales_today');
			}
		});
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
		if (none) return;
		if (parkedCloseChoice(closeAs, picked.length) !== 'close') return onboardPicked();
		const label = CLOSED_STATUSES.find((s) => s.value === closeAs)?.label ?? closeAs;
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

	const rowDetail = (i: ParkedItem) =>
		[i.company_name, (i.owner_name ?? 'Nobody'), i.tries === 1 ? '1 try' : `${i.tries} tries`].filter(Boolean).join(' · ');
	const when = (iso: string) =>
		new Date(iso).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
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
	<div class="bar" role="group" aria-label="With the selected leads">
		<div class="who">
			<label class="check">
				<input type="checkbox" checked={all} onchange={(e) => toggleAll(e.currentTarget.checked)} data-testid="parked-all" />
				Select all
			</label>
			{#if !none}<span class="count" aria-live="polite">{plural(picked.length)} selected</span>{/if}
		</div>
		<div class="act">
			<div class="pick">
				<label for="parked-to">Bring back to</label>
				<div class="with">
					<Select id="parked-to" bind:value={to} options={[{ value: '', label: 'Their own rep' }, ...reps.map((r) => ({ value: r.user_id, label: r.name }))]} testid="parked-to" />
					<button type="button" class="btn quiet" aria-disabled={none ? 'true' : undefined} aria-describedby={none ? 'parked-picked' : undefined} onclick={bringBack} data-testid="parked-bring-back">Bring back</button>
				</div>
			</div>
			<div class="pick">
				<label for="parked-close-as">Close as</label>
				<div class="with">
					<Select id="parked-close-as" bind:value={closeAs} options={CLOSED_STATUSES} testid="parked-close-as" />
					<button type="button" class="btn quiet" aria-disabled={none ? 'true' : undefined} aria-describedby={none ? 'parked-picked' : undefined} onclick={close} data-testid="parked-close">Close</button>
				</div>
			</div>
			{#if none}<p class="why" id="parked-picked">Select leads to bring them back or close them.</p>{/if}
		</div>
	</div>

	<List
		label="Parked leads"
		count={items.length}
		columns={{ lead: true, name: 'Lead', detail: 'Company, rep and tries', date: 'Parked on' }}
		testid="parked-table"
	>
		{#each items as i (i.person_id)}
			<ListRow
				name={i.name}
				href="/sales/people/{i.person_id}"
				detail={rowDetail(i)}
				date={when(i.parked_at)}
				testid="parked-row"
			>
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
	.who {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--hit);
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
	/* Why the buttons are greyed, right under them. */
	.why {
		flex-basis: 100%;
		margin: 0;
		color: var(--text-2);
		text-align: end;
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
		.why {
			text-align: start;
		}
		.with {
			flex-wrap: wrap;
		}
	}
	.more {
		margin-top: var(--space-4);
	}
</style>
