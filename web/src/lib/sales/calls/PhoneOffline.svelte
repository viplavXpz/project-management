<script lang="ts">
	/**
	 * Call pressed while the browser phone is offline (UI redesign, Part 4): the page says so, with
	 * both ways on, instead of doing nothing. Nothing is dialled until the rep picks one.
	 *
	 * "Reconnect" reloads the page (R46: the SDK has no sure way to start the phone again inside the
	 * page), and says so beside it. It is offered only in the phone tab, with no call in hand and no
	 * outcome waiting (`onreconnect` null otherwise; `held` says why when an outcome waits).
	 */
	let { onreconnect, reconnecting = false, timedOut = false, held = '', onmyphone }: {
		/** Reconnect the browser phone (`phone.state.reconnect`: reloads the page); null where it is
		 *  not offered. */
		onreconnect: (() => void) | null;
		/** A registration is under way: "Reconnecting…", pressed again it does nothing. */
		reconnecting?: boolean;
		/** The last registration got no answer in time. */
		timedOut?: boolean;
		/** Why Reconnect is not offered now (an outcome waits), shown in its place. */
		held?: string;
		/** Dial from the rep's own phone (`fromMyPhone`). */
		onmyphone: () => void;
	} = $props();
	const uid = $props.id();
</script>

<div class="offline" role="alert" data-testid="phone-offline">
	<p>The phone is offline. Reconnect, or call from your own phone.</p>
	<div class="actions">
		{#if onreconnect}
			<button
				type="button"
				class="btn quiet"
				aria-disabled={reconnecting ? 'true' : undefined}
				aria-describedby="{uid}-how"
				onclick={() => {
					if (!reconnecting) onreconnect();
				}}
				data-testid="phone-reconnect">{reconnecting ? 'Reconnecting…' : 'Reconnect'}</button
			>
		{/if}
		<button type="button" class="btn quiet" onclick={onmyphone} data-testid="phone-call-mine">Call from my phone</button>
	</div>
	{#if onreconnect}
		<p class="how" id="{uid}-how" data-testid="phone-reconnect-how">
			{#if timedOut}<span data-testid="phone-timed-out">The phone did not connect in time.</span>{/if}
			Reloads this page to reconnect the phone.
		</p>
	{:else if held}
		<p class="how" data-testid="phone-reconnect-held">{held}</p>
	{/if}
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
	.how {
		flex: 1 1 100%;
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
