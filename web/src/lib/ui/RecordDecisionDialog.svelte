<script lang="ts">
	/**
	 * Record a client decision made outside the portal: how and when they agreed, and a note the
	 * client reads in their history. A native modal `<dialog>` (focus stays inside it), focus
	 * returns to the control that opened it. Nothing is sent until the fields pass the server's
	 * rules. The dialog stays open while the request is on its way and when the server refuses
	 * it, so what was typed is never lost (P-10); it closes when the record is saved.
	 */
	import { tick } from 'svelte';
	import { codeText } from '$lib/admin/errors';
	import { CHANNELS, CHANNEL_LABEL } from '$lib/project/history';
	import { NETWORK_ERROR } from './mutate.svelte';
	import {
		MAX_NOTE,
		NOTE_COUNTER_FROM,
		agreementBody,
		agreementProblems,
		noteLength,
		todayLocal,
		type AgreementProblems,
		type RecordRequest
	} from './record.svelte';

	let {
		request,
		onfinish
	}: {
		/** The open request, or null when the dialog is closed. */
		request: RecordRequest | null;
		/** The dialog is done: saved, cancelled, or refused as out of date. */
		onfinish: () => void;
	} = $props();

	let dialog: HTMLDialogElement | undefined = $state();
	let firstRadio: HTMLInputElement | undefined = $state();
	let returnFocus: HTMLElement | null = null;

	let via = $state('');
	let agreedOn = $state('');
	let note = $state('');
	let today = $state(todayLocal());
	let problems = $state<AgreementProblems>({});
	let tried = $state(false);
	/** The request is on its way: the dialog stays open and cannot be dismissed. */
	let sending = $state(false);
	/** The server's refusal, shown where the person is looking. */
	let serverMessage = $state('');

	const length = $derived(noteLength(note));

	$effect(() => {
		const current = request;
		if (!dialog) return;
		if (current && !dialog.open) {
			returnFocus = document.activeElement as HTMLElement | null;
			today = todayLocal();
			via = '';
			agreedOn = today;
			note = '';
			problems = {};
			tried = false;
			sending = false;
			serverMessage = '';
			dialog.showModal();
			tick().then(() => firstRadio?.focus());
		} else if (!current && dialog.open) {
			dialog.close();
		}
	});

	// Once the person has tried to confirm, the messages follow their edits.
	$effect(() => {
		const values = { via, agreed_on: agreedOn, note };
		if (tried) problems = agreementProblems(values, today, request?.min);
	});

	function finish() {
		dialog?.close();
		const done = onfinish;
		done();
		returnFocus?.focus();
	}

	async function confirm(event: SubmitEvent) {
		event.preventDefault();
		if (sending || !request) return;
		tried = true;
		serverMessage = '';
		const values = { via, agreed_on: agreedOn, note };
		problems = agreementProblems(values, today, request.min);
		if (problems.via || problems.agreed_on || problems.note) {
			tick().then(() => {
				const first = problems.via ? firstRadio : problems.agreed_on ? dateInput : noteInput;
				first?.focus();
			});
			return;
		}
		sending = true;
		try {
			const outcome = await request.submit(agreementBody(values));
			if (outcome.done || !outcome.keepOpen) {
				sending = false;
				finish();
				return;
			}
			serverMessage = outcome.message;
		} catch {
			serverMessage = NETWORK_ERROR;
		}
		sending = false;
		await tick();
		messageEl?.focus();
	}

	/** Escape and Cancel do nothing while the record is being sent (it would be lost from view). */
	function cancel() {
		if (!sending) finish();
	}

	let messageEl: HTMLParagraphElement | undefined = $state();
	let dateInput: HTMLInputElement | undefined = $state();
	let noteInput: HTMLTextAreaElement | undefined = $state();
</script>

<dialog
	bind:this={dialog}
	class="record"
	aria-labelledby="record-title"
	aria-describedby="record-summary record-permanent"
	oncancel={(e) => {
		e.preventDefault();
		cancel();
	}}
>
	{#if request}
		<form onsubmit={confirm} novalidate>
			<h2 id="record-title">{request.title}</h2>
			<p id="record-summary">{request.summary}</p>
			{#if request.items?.length}
				<ul class="items">
					{#each request.items as item, i (i)}
						<li>{item}</li>
					{/each}
				</ul>
			{/if}

			<p id="record-permanent" class="permanent" data-testid="record-permanent">
				This can't be undone. To correct it, record a new decision. Both stay in the history.
			</p>

			<fieldset aria-describedby={problems.via ? 'record-via-error' : undefined}>
				<legend>How did they agree?</legend>
				<div class="channels">
					{#each CHANNELS as channel, i (channel)}
						<label class="channel">
							{#if i === 0}
								<input type="radio" name="record-via" value={channel} bind:group={via} bind:this={firstRadio} />
							{:else}
								<input type="radio" name="record-via" value={channel} bind:group={via} />
							{/if}
							{CHANNEL_LABEL[channel]}
						</label>
					{/each}
				</div>
				{#if problems.via}
					<p id="record-via-error" class="error">{codeText(problems.via)}</p>
				{/if}
			</fieldset>

			<label class="field" for="record-agreed-on">When?</label>
			<input
				id="record-agreed-on"
				type="date"
				max={today}
				min={request.min}
				bind:value={agreedOn}
				bind:this={dateInput}
				aria-invalid={problems.agreed_on ? 'true' : undefined}
				aria-describedby={problems.agreed_on ? 'record-date-error' : undefined}
			/>
			{#if problems.agreed_on}
				<p id="record-date-error" class="error">{codeText(problems.agreed_on)}</p>
			{/if}

			<label class="field" for="record-note">Note for the record</label>
			<textarea
				id="record-note"
				rows="3"
				bind:value={note}
				bind:this={noteInput}
				aria-invalid={problems.note ? 'true' : undefined}
				aria-describedby={['record-note-hint', length >= NOTE_COUNTER_FROM ? 'record-note-count' : '', problems.note ? 'record-note-error' : '']
					.filter(Boolean)
					.join(' ')}
			></textarea>
			<p id="record-note-hint" class="muted">The client sees this note in their history.</p>
			{#if length >= NOTE_COUNTER_FROM}
				<p id="record-note-count" class="muted" class:over={length > MAX_NOTE} aria-live="polite">
					{length} of {MAX_NOTE} characters
				</p>
			{/if}
			{#if problems.note}
				<p id="record-note-error" class="error">{codeText(problems.note)}</p>
			{/if}

			{#if serverMessage}
				<p class="error server" role="alert" tabindex="-1" bind:this={messageEl} data-testid="record-error">
					{serverMessage}
				</p>
			{/if}

			<div class="buttons">
				<button type="button" class="btn secondary" aria-disabled={sending ? 'true' : undefined} onclick={cancel}>
					Cancel
				</button>
				<button type="submit" class="btn" aria-disabled={sending ? 'true' : undefined}>
					{sending ? 'Recording…' : request.confirmLabel}
				</button>
			</div>
		</form>
	{/if}
</dialog>

<style>
	.record {
		width: min(32rem, calc(100vw - 2 * var(--space-4)));
		max-height: calc(100vh - 2 * var(--space-4));
		overflow-y: auto;
		background: var(--surface-1);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		padding: var(--space-5);
		overflow-wrap: anywhere;
	}
	.record::backdrop {
		background: rgb(0 0 0 / 0.6);
	}
	h2 {
		font-size: 1.15rem;
	}
	.items {
		margin-top: var(--space-1);
	}
	fieldset {
		border: 0;
		padding: 0;
		margin: var(--space-4) 0 0;
	}
	legend,
	.field {
		display: block;
		font-weight: 600;
		color: var(--text-strong);
		margin-bottom: var(--space-1);
	}
	.field {
		margin-top: var(--space-4);
	}
	.channels {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
	}
	.channel {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: 44px;
	}
	textarea,
	input[type='date'] {
		width: 100%;
		box-sizing: border-box;
	}
	.error {
		color: var(--danger);
		margin-top: var(--space-1);
	}
	.permanent {
		margin-top: var(--space-3);
		font-weight: 600;
		color: var(--text-strong);
	}
	.server {
		font-weight: 600;
	}
	.over {
		color: var(--danger);
		font-weight: 600;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
</style>
