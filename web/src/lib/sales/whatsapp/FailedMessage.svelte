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
	 *
	 * Round 7: a retry WhatsApp or the server refuses says why under the row, in its alert, whatever
	 * the composer shows (4.6: `onretry` gives the refusal sentence); each Retry is described by
	 * its own message's error, and Send again and Cancel by the question (4.8).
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
		/** Sends it again; a string it gives back is why the send was refused (shown here). */
		onretry?: (m: FailedWa) => unknown;
		/** Where focus goes after Send again (the message box), when there is one. */
		messageBox?: () => HTMLElement | null | undefined;
	} = $props();

	const uid = $props.id();
	const errorId = `${uid}-error`;
	const askId = `${uid}-ask`;
	let asking = $state(false);
	/** Why the last retry was refused, when the parent says. */
	let refused = $state('');
	/** Our own press, until its send settles (a parent that does not pass `busy`). */
	let pressed = $state(false);
	let retryButton = $state<HTMLButtonElement | null>(null);
	let cancelButton = $state<HTMLButtonElement | null>(null);
	const grey = $derived(busy || pressed);

	async function send() {
		if (grey || !onretry) return;
		pressed = true;
		refused = '';
		try {
			const r = await onretry(message);
			refused = typeof r === 'string' ? r : '';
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
	<p class="problem" role="alert" id={errorId}>
		{message.error ?? 'WhatsApp did not accept the message.'}
		{#if refused}<span class="refused" data-testid="wa-retry-refused">{refused}</span>{/if}
	</p>
	{#if onretry}
		{#if asking}
			<p class="ask" data-testid="wa-retry-ask">
				<span id={askId}>It may have gone already. Send again?</span>
				<button type="button" class="btn text small" aria-describedby={askId} aria-disabled={grey ? 'true' : undefined} onclick={sendAgain} data-testid="wa-send-again">Send again</button>
				<button type="button" class="btn text small" aria-describedby={askId} bind:this={cancelButton} onclick={cancel} data-testid="wa-retry-cancel">Cancel</button>
			</p>
		{:else}
			<button type="button" class="btn text small" bind:this={retryButton} aria-describedby={errorId} aria-disabled={grey ? 'true' : undefined} onclick={retry} data-testid="wa-retry">Retry</button>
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
	/* The refusal of a retry, on its own line under the error. */
	.refused {
		display: block;
		color: var(--text-strong);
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
