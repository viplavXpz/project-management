<script lang="ts">
	/**
	 * The parked list (design §9.1): select some or all, then "Bring back to…" (their own rep or
	 * another, tries reset, on tomorrow's list) or "Close as…" a closed status.
	 */
	import { invalidate } from '$app/navigation';
	import { api, postJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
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
		<label class="check">
			<input type="checkbox" checked={all} onchange={(e) => toggleAll(e.currentTarget.checked)} data-testid="parked-all" />
			Select all
		</label>
		<span class="count">{none ? 'None selected' : `${plural(picked.length)} selected`}</span>
		<span class="gap"></span>
		<div class="pick">
			<label for="parked-to">Bring back to</label>
			<Select id="parked-to" bind:value={to} options={[{ value: '', label: 'Their own rep' }, ...reps.map((r) => ({ value: r.user_id, label: r.name }))]} testid="parked-to" />
		</div>
		<button type="button" class="btn quiet" aria-disabled={none ? 'true' : undefined} onclick={bringBack} data-testid="parked-bring-back">Bring back</button>
		<div class="pick">
			<label for="parked-close-as">Close as</label>
			<Select id="parked-close-as" bind:value={closeAs} options={CLOSED_STATUSES} testid="parked-close-as" />
		</div>
		<button type="button" class="btn quiet" aria-disabled={none ? 'true' : undefined} onclick={close} data-testid="parked-close">Close</button>
	</div>

	<table class="table" data-testid="parked-table">
		<caption class="sr-only">Parked leads</caption>
		<thead>
			<tr><th scope="col"><span class="sr-only">Selected</span></th><th scope="col">Person</th><th scope="col">Rep</th><th scope="col">Tries</th><th scope="col">Parked</th></tr>
		</thead>
		<tbody>
			{#each items as i (i.person_id)}
				<tr data-testid="parked-row">
					<td>
						<input
							type="checkbox"
							aria-label="Select {i.name}"
							checked={picked.includes(i.person_id)}
							onchange={(e) => toggle(i.person_id, e.currentTarget.checked)}
						/>
					</td>
					<td><a href="/sales/people/{i.person_id}">{i.name}</a>{#if i.company_name}<span class="co"> · {i.company_name}</span>{/if}</td>
					<td>{i.owner_name ?? 'Nobody'}</td>
					<td class="num">{i.tries}</td>
					<td class="num">{when(i.parked_at)}</td>
				</tr>
			{/each}
		</tbody>
	</table>
	{#if nextCursor}
		<p class="more"><a href="?cursor={encodeURIComponent(nextCursor)}">Next page</a></p>
	{/if}
{/if}

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
	}
	.gap {
		flex: 1;
	}
	.check,
	.pick {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
	}
	.count {
		color: var(--text-2);
	}
	.table {
		width: 100%;
		border-collapse: collapse;
	}
	.table th,
	.table td {
		padding: var(--space-2) var(--space-3);
		border-bottom: 1px solid var(--border);
		text-align: left;
	}
	.co {
		color: var(--text-2);
	}
	.more {
		margin-top: var(--space-4);
	}
</style>
