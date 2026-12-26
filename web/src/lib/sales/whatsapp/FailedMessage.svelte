<script lang="ts" module>
	import type { WaMessage } from './types';

	/** A message as the thread gives it, with the round 6 flag (4.8). */
	export type FailedWa = WaMessage & { may_have_gone?: boolean };

	/**
	 * A send Meta didn't answer for (a timeout, a 5xx): it may have gone already, so Retry asks
	 * before sending a second copy (round 5, 4.3). The server says so as a flag (round 6, 4.8),
	 * never read from the words.
	 */
	export function mayHaveGone(m: Pick<FailedWa, 'may_have_gone'>): boolean {
		return m.may_have_gone === true;
	}
</script>

<script lang="ts">
	/**
	 * A message that did not go: why, in plain words, and Retry (round 6, 4.3). One row for the
	 * lead page's Activity and the WhatsApp thread. A send that may have gone asks "Send again?"
	 * first; Retry is grey while a send is on its way, so a double press sends once.
	 *
	 * Focus (round 6, 4.4): asking moves it to Cancel; Cancel brings it back to Retry; Send again
	 * takes it to the message box when there is one (else back to Retry). The question sits outside
	 * the alert, so the error is read once and the question when it appears.
	 */
	import { tick } from 'svelte';

	let {
		message,
		busy = false,
		onretry,
		messageBox
	}: {
		message: FailedWa;
		/** A send is on its way: Retry is grey and does nothing. */
		busy?: boolean;
		onretry?: (m: FailedWa) => unknown;
		/** Where focus goes after Send again (the message box), when there is one. */
		messageBox?: () => HTMLElement | null | undefined;
	} = $props();

	let asking = $state(false);
	/** Our own press, until its send settles (a parent that does not pass `busy`). */
	let pressed = $state(false);
	let retryButton = $state<HTMLButtonElement | null>(null);
	let cancelButton = $state<HTMLButtonElement | null>(null);
	const grey = $derived(busy || pressed);

	async function send() {
		if (grey || !onretry) return;
		pressed = true;
		try {
			await onretry(message);
		} finally {
			pressed = false;
		}
	}

	async function retry() {
		if (grey) return;
		if (mayHaveGone(message)) {
			asking = true;
			await tick();
			cancelButton?.focus();
			return;
		}
		await send();
	}

	async function sendAgain() {
		if (grey) return;
		asking = false;
		const going = send();
		await tick();
		(messageBox?.() ?? retryButton)?.focus();
		await going;
	}

	async function cancel() {
		asking = false;
		await tick();
		retryButton?.focus();
	}
</script>

<div class="failed" data-testid="wa-failed">
	<p class="problem" role="alert">{message.error ?? 'WhatsApp did not accept the message.'}</p>
	{#if onretry}
		{#if asking}
			<p class="ask" data-testid="wa-retry-ask">
				<span>It may have gone already. Send again?</span>
				<button type="button" class="btn text small" aria-disabled={grey ? 'true' : undefined} onclick={sendAgain} data-testid="wa-send-again">Send again</button>
				<button type="button" class="btn text small" bind:this={cancelButton} onclick={cancel} data-testid="wa-retry-cancel">Cancel</button>
			</p>
		{:else}
			<button type="button" class="btn text small" bind:this={retryButton} aria-disabled={grey ? 'true' : undefined} onclick={retry} data-testid="wa-retry">Retry</button>
		{/if}
	{/if}
</div>

<style>
	.failed {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		min-width: 0;
		font: var(--t-tiny);
	}
	.problem {
		margin: 0;
		color: var(--danger);
	}
	.ask {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		color: var(--text-strong);
	}
	.btn.text.small {
		padding-inline: 0;
	}
</style>
