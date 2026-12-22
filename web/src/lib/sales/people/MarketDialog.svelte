<script lang="ts">
	/**
	 * "Change market…" (22 Dec 2026): the sales manager and Admins move a lead to the other market.
	 * A dry run on choosing says what would happen; a worked lead whose SDR works the old market
	 * needs someone in the new one (`ask_who`). Nothing changes until "Change market".
	 */
	import { api, postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { marketLabel, marketOptions, type Market, type MarketRep } from '../market';
	import { marketChangedText, takerOptions } from './market-change';
	import { PEOPLE_MESSAGES } from './messages';

	let { open = $bindable(false), personId, name, market }: {
		open?: boolean;
		personId: string;
		name: string;
		/** The lead's market now. */
		market: Market | null;
	} = $props();

	const url = $derived(`/api/sales/people/${personId}/market`);
	let chosen = $state<Market | null>(null);
	let askWho = $state(false);
	let to = $state('');
	let reps = $state<MarketRep[]>([]);
	let message = $state('');
	/** The dry run of the latest choice has not answered yet. */
	let checking = $state(false);
	let asked = 0;
	const mutator = createMutator();

	$effect(() => {
		if (!open) return;
		void personId;
		chosen = null;
		askWho = false;
		to = '';
		message = '';
		checking = false;
		asked++;
	});

	async function choose(next: Market) {
		chosen = next;
		askWho = false;
		to = '';
		message = '';
		const mine = ++asked;
		if (next === market) {
			checking = false;
			return;
		}
		checking = true;
		try {
			const res = await postJson(fetch, url, { market: next, dry_run: true });
			const body = (await res.json().catch(() => null)) as { outcome?: string; message?: string } | null;
			if (mine !== asked) return;
			if (!res.ok) message = body?.message ?? 'That could not be checked. Try again.';
			else if (body?.outcome === 'ask_who') {
				const list = await api(fetch, '/api/sales/reps');
				if (!list.ok) throw new Error();
				const all = ((await list.json()) as { reps: MarketRep[] }).reps;
				if (mine !== asked) return;
				reps = all;
				askWho = true;
			}
		} catch {
			if (mine === asked) message = 'We could not reach the server. Choose again.';
		}
		if (mine === asked) checking = false;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (checking) return;
		const next = chosen;
		if (!next || next === market) {
			message = market ? `Choose the other market: this lead is ${marketLabel(market)} now.` : 'Choose a market.';
			return;
		}
		if (askWho && !to) {
			message = 'Choose who takes this lead.';
			return;
		}
		const taker = askWho ? (reps.find((r) => r.user_id === to)?.name ?? null) : null;
		const r = await mutator.run<{ outcome: string }>(
			() => postJson(fetch, url, { market: next, ...(askWho ? { to } : {}) }),
			{
				done: (d) => marketChangedText(d?.outcome, next, taker),
				messages: PEOPLE_MESSAGES,
				onOk: () => {
					open = false;
				}
			}
		);
		message = messageOf(r);
	}
</script>

<Dialog bind:open title="Market of {name}" dismissible={!mutator.busy}>
	<form class="ui-form" onsubmit={save} novalidate>
		<fieldset class="checks">
			<legend>Market</legend>
			{#each marketOptions() as m (m.value)}
				<label class="check">
					<input type="radio" name="lead-market" value={m.value} checked={(chosen ?? market) === m.value} onchange={() => void choose(m.value)} data-testid="market-{m.value}" />
					{m.label}
				</label>
			{/each}
		</fieldset>
		{#if askWho && chosen}
			<Field label="Who takes this lead?">
				{#snippet children(a)}<Select bind:value={to} options={takerOptions(reps, chosen!)} placeholder="Choose an SDR" testid="market-to" {...a.kit} />{/snippet}
			</Field>
		{/if}
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy || checking ? 'true' : undefined} data-testid="market-save">Change market</button>
		</div>
	</form>
</Dialog>
