<script lang="ts">
	/** The market of the list being imported (required). An Apollo list comes with a suggestion;
	 *  a sheet starts with nothing chosen. */
	import { marketOptions, type Market } from '../market';
	import { marketHint } from './counts';

	let { value = $bindable<Market | ''>(''), suggested = null, missing = false }: {
		value?: Market | '';
		suggested?: Market | null;
		/** Start was pressed with nothing chosen. */
		missing?: boolean;
	} = $props();
</script>

<fieldset class="market" aria-describedby={missing ? 'market-missing market-hint' : 'market-hint'} data-testid="import-market-choice">
	<legend>Market</legend>
	<div class="checks">
		{#each marketOptions() as o (o.value)}
			<label class="check"><input type="radio" name="import-market" value={o.value} bind:group={value} />{o.label}</label>
		{/each}
	</div>
	<p class="hint" id="market-hint">{marketHint(suggested)}</p>
	{#if missing}<p class="err" id="market-missing" role="alert">Choose the list's market.</p>{/if}
</fieldset>

<style>
	.market {
		margin: 0;
		padding: 0;
		border: 0;
	}
	legend {
		padding: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.hint,
	.err {
		margin: 0;
		color: var(--text-2);
	}
	.err {
		color: var(--danger);
	}
</style>
