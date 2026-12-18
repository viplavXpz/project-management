<script lang="ts">
	/**
	 * The answer to several dates asked for at once: the same two quiet buttons as one date
	 * (`DateAnswer`), the same optional "tell the studio why" on No, and Yes waits while the plan
	 * still blocks it.
	 */
	let { ready, busy, blocked = false, canFinish = true, onanswer }: {
		ready: boolean;
		busy: boolean;
		/** Yes has to wait for the plan (someone else confirms it); No does not. */
		blocked?: boolean;
		canFinish?: boolean;
		onanswer: (approve: boolean, note: string) => void;
	} = $props();

	const uid = $props.id();
	let declining = $state(false);
	let note = $state('');
	let field: HTMLInputElement | undefined = $state();
	$effect(() => {
		if (declining) field?.focus();
	});
</script>

{#if canFinish}
	{#if blocked}<p data-testid="decide-wait">You can say yes once the dates are confirmed.</p>{/if}
	{#if declining}
		<form
			onsubmit={(e) => {
				e.preventDefault();
				onanswer(false, note.trim());
			}}
		>
			<label for="{uid}-n">Tell the studio why (optional)</label>
			<input id="{uid}-n" class="input" type="text" maxlength="500" bind:this={field} bind:value={note} />
			<div class="two">
				<button type="submit" class="btn quiet" aria-disabled={busy ? 'true' : undefined}>Keep the dates</button>
				<button type="button" class="btn text" onclick={() => (declining = false)}>Back</button>
			</div>
		</form>
	{:else}
		<div class="two">
			{#if !blocked}
				<button type="button" class="btn quiet" disabled={!ready} aria-disabled={busy ? 'true' : undefined} onclick={() => onanswer(true, '')}>Approve the new dates</button>
			{/if}
			<button type="button" class="btn quiet" disabled={!ready} aria-disabled={busy ? 'true' : undefined} onclick={() => (declining = true)}>Keep the dates</button>
		</div>
	{/if}
{/if}

<style>
	p {
		margin: 0;
	}
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-2);
		margin-top: var(--space-3);
		max-width: 480px;
	}
	.two > :only-child {
		grid-column: 1 / -1;
	}
	form {
		display: grid;
		gap: var(--space-1);
		margin-top: var(--space-3);
		max-width: 480px;
	}
	label {
		font: var(--t-label);
		color: var(--text-2);
	}
	@media (max-width: 767px) {
		.two {
			grid-template-columns: 1fr;
			max-width: none;
		}
	}
</style>
