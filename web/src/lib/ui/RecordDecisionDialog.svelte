<script lang="ts">
	/**
	 * Record a client decision made outside the portal: how and when they agreed, and a note the
	 * client reads in their history. A native modal `<dialog>` (focus stays inside it), focus
	 * returns to the control that opened it. Nothing is sent until the fields pass the server's
	 * rules; the caller sends the agreement.
	 */
	import { tick } from 'svelte';
	import { codeText } from '$lib/admin/errors';
	import { CHANNELS, CHANNEL_LABEL } from '$lib/project/history';
	import type { AgreementBody } from '$lib/project/types';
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
		onfinish: (agreement: AgreementBody | null) => void;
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
			dialog.showModal();
			tick().then(() => firstRadio?.focus());
		} else if (!current && dialog.open) {
			dialog.close();
		}
	});

	// Once the person has tried to confirm, the messages follow their edits.
	$effect(() => {
		const values = { via, agreed_on: agreedOn, note };
		if (tried) problems = agreementProblems(values, today);
	});

	function finish(agreement: AgreementBody | null) {
		dialog?.close();
		onfinish(agreement);
		returnFocus?.focus();
	}

	function confirm(event: SubmitEvent) {
		event.preventDefault();
		tried = true;
		const values = { via, agreed_on: agreedOn, note };
		problems = agreementProblems(values, today);
		if (problems.via || problems.agreed_on || problems.note) {
			tick().then(() => {
				const first = problems.via ? firstRadio : problems.agreed_on ? dateInput : noteInput;
				first?.focus();
			});
			return;
		}
		finish(agreementBody(values));
	}

	let dateInput: HTMLInputElement | undefined = $state();
	let noteInput: HTMLTextAreaElement | undefined = $state();
</script>

<dialog
	bind:this={dialog}
	class="record"
	aria-labelledby="record-title"
	aria-describedby="record-summary"
	oncancel={(e) => {
		e.preventDefault();
		finish(null);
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

			<div class="buttons">
				<button type="button" class="btn secondary" onclick={() => finish(null)}>Cancel</button>
				<button type="submit" class="btn">{request.confirmLabel}</button>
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
