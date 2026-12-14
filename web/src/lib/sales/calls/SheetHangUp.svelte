<script lang="ts">
	/**
	 * The call's Hang up inside a sheet that holds the focus (the phone's outcome sheet): the call
	 * card stays on top of the sheet for a pointer, but the sheet keeps Tab inside itself, so a
	 * keyboard reaches Hang up here. Shown only while a call in this tab can be hung up.
	 */
	import { phone } from './phone.svelte';

	const hangup = $derived(phone.state.hangup);
</script>

{#if hangup}
	<p class="line" data-testid="sheet-call">
		<span>{phone.state.onCall ? 'On a call' : 'Calling'}</span>
		<button type="button" class="btn danger" onclick={() => hangup()} data-testid="sheet-hang-up">Hang up</button>
	</p>
{/if}

<style>
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin: var(--space-3) 0 0;
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		color: var(--text-strong);
	}
</style>
