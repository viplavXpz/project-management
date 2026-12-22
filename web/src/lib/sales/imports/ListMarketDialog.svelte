<script lang="ts">
	/**
	 * A list's market changed by the sales manager: choose it, see what happens to the list's
	 * leads (a dry run), then change it. Leads never called go back to the new market's fresh
	 * pool; for leads already worked, who takes them is asked.
	 */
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
	import { listMarketBody, takersFor } from './order';
	import type { ListView } from './types';

	type Result = components['schemas']['ListMarketResult'];
	type Rep = components['schemas']['SalesRepView'];

	let { list, onclose }: { list: ListView; onclose: () => void } = $props();

	let open = $state(true);
	let market = $state<Market | ''>('');
	let counted = $state<Result | null>(null);
	let moveLeads = $state(true);
	let to = $state('');
	let reps = $state<Rep[]>([]);
	let message = $state('');
	let busy = $state(false);

	const askWho = $derived(moveLeads && (counted?.ask_who ?? 0) > 0);
	const takers = $derived(market ? takersFor(reps, market) : []);
	const ready = $derived(!!counted && counted.market === market && !busy);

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
		const r = await result<Result>(() => setListMarket(fetch, list.id, { market: m, dry_run: true }));
		if (mine !== asked) return;
		if (r.ok) counted = r.data;
		else message = r.message;
	}

	async function save() {
		if (!ready || !market || !counted) return;
		if (askWho && !to) {
			message = 'Choose who takes the leads already worked.';
			return;
		}
		busy = true;
		message = '';
		const chosen = market;
		const body = listMarketBody(chosen, counted.leads, moveLeads, counted.ask_who, to);
		const r = await result<Result>(() => setListMarket(fetch, list.id, body));
		busy = false;
		if (!r.ok) {
			message = r.message;
			return;
		}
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
						<input type="radio" name="list-market" value={o.value} bind:group={market} onchange={() => choose(o.value)} />{o.label}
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
		{#if counted && askWho}
			<Field label="Who takes the {n(counted.ask_who)} {counted.ask_who === 1 ? 'lead' : 'leads'} already worked?">
				{#snippet children(a)}
					<Select bind:value={to} options={takers.map((t) => ({ value: t.user_id, label: repWithMarket(t) }))} testid="list-market-to" {...a.kit} />
				{/snippet}
			</Field>
		{/if}
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={close}>Cancel</button>
			<button type="button" class="btn" aria-disabled={ready ? undefined : 'true'} onclick={save} data-testid="list-market-save">Change market</button>
		</div>
	</div>
</Dialog>

<style>
	.body {
		display: grid;
		gap: var(--space-3);
	}
	.pick {
		margin: 0;
		padding: 0;
		border: 0;
	}
</style>
