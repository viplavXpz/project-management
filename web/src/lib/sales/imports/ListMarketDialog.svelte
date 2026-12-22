<script lang="ts">
	/**
	 * A list's market changed by the sales manager: its market now is shown and chosen, the other
	 * one is chosen, a dry run says what happens to the list's leads, then Change market. Leads
	 * never called go back to the new market's fresh pool (and the count says so); for leads
	 * already worked, who takes them is asked. "Also move the leads" is ticked again on every
	 * new choice.
	 */
	import { untrack } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { api } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { marketLabel, marketOptions, repWithMarket, type Market } from '../market';
	import { result, setListMarket } from './api';
	import { n } from './counts';
	import { keptLine, listMarketBody, listMarketProblem, takersFor, toPoolLine } from './order';
	import type { ListView } from './types';

	type Result = components['schemas']['ListMarketResult'];
	type Rep = components['schemas']['SalesRepView'];

	let { list, onclose }: { list: ListView; onclose: () => void } = $props();

	let open = $state(true);
	// Starts on the list's market now; choosing it again changes nothing.
	let market = $state<Market | ''>(untrack(() => list.market ?? ''));
	let counted = $state<Result | null>(null);
	let moveLeads = $state(true);
	let to = $state('');
	let reps = $state<Rep[]>([]);
	let message = $state('');
	let attempt = $state(0);
	let busy = $state(false);

	const askWho = $derived(moveLeads && (counted?.ask_who ?? 0) > 0);
	const takers = $derived(market ? takersFor(reps, market) : []);
	const ready = $derived(!!counted && counted.market === market && market !== list.market && !busy);
	// Greyed only while it works (the dry run of a new choice, or the save): with nothing to
	// change yet it stays pressable and says why ("Choose the other market…"), as on a lead.
	const working = $derived(busy || (!!market && market !== list.market && !counted && !message));
	const toPool = $derived(counted && market && moveLeads ? toPoolLine(counted.to_pool, market) : '');
	const stay = $derived(counted && moveLeads ? keptLine(counted.kept) : '');

	function fail(text: string) {
		message = text;
		attempt++;
	}

	void api(fetch, '/api/sales/reps')
		.then(async (res) => {
			if (res.ok) reps = ((await res.json()) as { reps: Rep[] }).reps;
		})
		.catch(() => {});

	let asked = 0;
	async function choose(m: Market) {
		const mine = ++asked;
		counted = null;
		to = '';
		message = '';
		moveLeads = true;
		if (m === list.market) return;
		const r = await result<Result>(() => setListMarket(fetch, list.id, { market: m, dry_run: true }));
		if (mine !== asked) return;
		if (r.ok) counted = r.data;
		else fail(r.message);
	}

	async function save() {
		if (busy) return;
		const problem = listMarketProblem(market, list.market);
		if (problem) return fail(problem);
		// The dry run has not answered yet.
		if (!ready || !market || !counted) return;
		if (askWho && !to) return fail('Choose who takes the leads already worked.');
		busy = true;
		message = '';
		const chosen = market;
		const body = listMarketBody(chosen, counted.leads, moveLeads, counted.ask_who, to);
		const r = await result<Result>(() => setListMarket(fetch, list.id, body));
		busy = false;
		if (!r.ok) return fail(r.message);
		toast(`${list.name} is ${marketLabel(chosen)} now`);
		open = false;
		onclose();
		await invalidateAll();
	}

	function close() {
		open = false;
		onclose();
	}
</script>

<Dialog bind:open title="Market of {list.name}" size="sm" onOpenChange={(o) => !o && close()}>
	<div class="ui-form body">
		<fieldset class="pick">
			<legend class="sr-only">Market</legend>
			<div class="checks">
				{#each marketOptions() as o (o.value)}
					<label class="check">
						<input type="radio" name="list-market" value={o.value} bind:group={market} onchange={() => choose(o.value)} data-testid="list-market-{o.value}" />{o.label}{o.value === list.market ? ' (now)' : ''}
					</label>
				{/each}
			</div>
		</fieldset>
		{#if counted && market && counted.leads > 0}
			<label class="check">
				<input type="checkbox" bind:checked={moveLeads} data-testid="list-market-move" />
				Also move the {n(counted.leads)} {counted.leads === 1 ? 'lead' : 'leads'} in this list to {marketLabel(market)}
			</label>
		{/if}
		{#if toPool}<p class="pool" data-testid="list-market-pool">{toPool}</p>{/if}
		{#if stay}<p class="pool" data-testid="list-market-kept">{stay}</p>{/if}
		{#if counted && askWho}
			<Field label="Who takes the {n(counted.ask_who)} {counted.ask_who === 1 ? 'lead' : 'leads'} already worked?">
				{#snippet children(a)}
					<Select bind:value={to} options={takers.map((t) => ({ value: t.user_id, label: repWithMarket(t) }))} placeholder="Choose an SDR" testid="list-market-to" {...a.kit} />
				{/snippet}
			</Field>
		{/if}
		<FormMessage {message} {attempt} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={close}>Cancel</button>
			<button type="button" class="btn" aria-disabled={working ? 'true' : undefined} onclick={save} data-testid="list-market-save">Change market</button>
		</div>
	</div>
</Dialog>

<style>
	.body {
		display: grid;
		gap: var(--space-3);
	}
	.pool {
		margin: 0;
		color: var(--text-2);
	}
	.pick {
		margin: 0;
		padding: 0;
		border: 0;
	}
</style>
