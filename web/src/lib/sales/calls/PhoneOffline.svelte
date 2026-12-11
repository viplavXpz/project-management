<script lang="ts">
	/**
	 * Call pressed while the browser phone is offline (UI redesign, Part 4): the page says so, with
	 * both ways on, instead of doing nothing. Nothing is dialled until the rep picks one.
	 */
	let { onreconnect, reconnecting = false, onmyphone }: {
		/** Register the browser phone again (`phone.state.reconnect`); null where this tab cannot
		 *  (not the phone tab): no Reconnect then. */
		onreconnect: (() => void) | null;
		/** A registration is under way: "Reconnecting…", pressed again it does nothing. */
		reconnecting?: boolean;
		/** Dial from the rep's own phone (`fromMyPhone`). */
		onmyphone: () => void;
	} = $props();
</script>

<div class="offline" role="alert" data-testid="phone-offline">
	<p>The phone is offline. Reconnect, or call from your own phone.</p>
	<div class="actions">
		{#if onreconnect}
			<button
				type="button"
				class="btn quiet"
				aria-disabled={reconnecting ? 'true' : undefined}
				onclick={() => {
					if (!reconnecting) onreconnect();
				}}
				data-testid="phone-reconnect">{reconnecting ? 'Reconnecting…' : 'Reconnect'}</button
			>
		{/if}
		<button type="button" class="btn quiet" onclick={onmyphone} data-testid="phone-call-mine">Call from my phone</button>
	</div>
</div>

<style>
	.offline {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		margin: 0 0 var(--space-4);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
	}
	p {
		margin: 0;
		flex: 1 1 16rem;
		color: var(--text-strong);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
