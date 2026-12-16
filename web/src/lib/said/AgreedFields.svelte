<!--
	How they told you, when, and the note for the record: asked the same way wherever a client's
	decision is written down. The channel is never preselected (it is evidence), the note is
	prefilled from it and can be changed (owner answer 4). Today unless "Change" is pressed.
-->
<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { codeText } from '$lib/admin/errors';
	import { rowDay } from '$lib/format';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import { CHANNELS, CHANNEL_LABEL } from '$lib/project/history';
	import type { AgreementBody, Channel } from '$lib/project/types';
	import {
		MAX_NOTE,
		NOTE_COUNTER_FROM,
		agreementBody,
		agreementProblems,
		noteLength,
		todayLocal,
		type AgreementProblems
	} from '$lib/ui/record-rules';
	import { noteAfter } from './said';

	let { min, reader = 'The client', hideReader = false, touched = $bindable(false) }: {
		/** The earliest day they may have said it (the project's creation less a year). */
		min?: string;
		/** Who reads the note: "Kestrel". */
		reader?: string;
		/** UX 10.8: the dialog says who sees it once, at its foot: this line only says where the note goes. */
		hideReader?: boolean;
		/** Something was chosen or typed here (for the question before closing). */
		touched?: boolean;
	} = $props();

	const WORDS: Record<string, string> = {
		bad_channel: 'Choose how they told you.',
		agreement_note_required: 'Add a short note saying how and when they told you.',
		agreed_in_future: "The day they told you can't be later than today."
	};
	const say = (code: string) => WORDS[code] ?? codeText(code);

	const uid = $props.id();
	const today = todayLocal();
	let via = $state('');
	let agreedOn = $state(today);
	let changeDay = $state(false);
	let note = $state('');
	let tried = $state(false);
	let fields = $state<HTMLElement>();
	const values = $derived({ via, agreed_on: agreedOn, note });
	const problems = $derived<AgreementProblems>(tried ? agreementProblems(values, today, min) : {});
	const length = $derived(noteLength(note));

	$effect(() => {
		touched = via !== '' || note.trim() !== '' || agreedOn !== today;
	});

	function choose(channel: Channel) {
		via = channel;
		note = untrack(() => noteAfter(note, channel));
	}

	/** The agreement to send, or null: then the first problem is shown and has the focus. */
	export async function agreed(): Promise<AgreementBody | null> {
		tried = true;
		const p = agreementProblems(values, today, min);
		if (!p.via && !p.agreed_on && !p.note) return agreementBody(values);
		if (p.agreed_on) changeDay = true;
		await tick();
		fields?.querySelector<HTMLElement>(p.via ? 'input[type=radio]' : '[aria-invalid="true"]')?.focus();
		return null;
	}
</script>

<div class="agreed" bind:this={fields}>
	<fieldset aria-describedby={problems.via ? `${uid}-via` : undefined}>
		<legend>How did they tell you?</legend>
		<div class="channels">
			{#each CHANNELS as channel (channel)}
				<label class="channel" class:on={via === channel}>
					<input type="radio" name="{uid}-via" value={channel} checked={via === channel} onchange={() => choose(channel)} />
					{CHANNEL_LABEL[channel]}
				</label>
			{/each}
		</div>
		{#if problems.via}<p class="err" id="{uid}-via" role="alert">{say(problems.via)}</p>{/if}
	</fieldset>

	{#if changeDay}
		<div class="day">
			<label for="{uid}-day">When?</label>
			<DatePicker
				id="{uid}-day"
				label="When?"
				max={today}
				{min}
				bind:value={agreedOn}
				invalid={!!problems.agreed_on}
				describedBy={problems.agreed_on ? `${uid}-day-err` : undefined}
			/>
			{#if problems.agreed_on}<p class="err" id="{uid}-day-err" role="alert">{say(problems.agreed_on)}</p>{/if}
		</div>
	{:else}
		<p class="when">
			<span>When: <strong>{agreedOn === today ? 'Today' : rowDay(agreedOn)}</strong></span>
			<button
				type="button"
				class="btn quiet small"
				aria-label="Change when they told you"
				onclick={async () => {
					changeDay = true;
					await tick();
					document.getElementById(`${uid}-day`)?.focus();
				}}>Change</button
			>
		</p>
	{/if}

	<div class="note">
		<label for="{uid}-note">Note for the record</label>
		<textarea
			id="{uid}-note"
			class="input"
			rows="2"
			bind:value={note}
			aria-invalid={problems.note ? 'true' : undefined}
			aria-describedby="{uid}-note-hint{problems.note ? ` ${uid}-note-err` : ''}"
		></textarea>
		<p class="small" id="{uid}-note-hint">
			{hideReader ? 'The note goes in the history with their answer.' : `${reader} sees this note in the history.`}{#if length >= NOTE_COUNTER_FROM}
				<span class:over={length > MAX_NOTE} aria-live="polite">{length} of {MAX_NOTE} characters</span>{/if}
		</p>
		{#if problems.note}<p class="err" id="{uid}-note-err" role="alert">{say(problems.note)}</p>{/if}
	</div>
</div>

<style>
	.agreed {
		display: grid;
		gap: var(--space-4);
	}
	fieldset {
		border: 0;
		margin: 0;
		padding: 0;
		min-width: 0;
	}
	legend,
	.day label,
	.note label {
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	.channels {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.channel {
		position: relative;
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		padding: 0 var(--space-3);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		font: var(--t-strong);
		color: var(--text-strong);
		cursor: pointer;
	}
	.channel input {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		margin: 0;
		opacity: 0;
		cursor: pointer;
	}
	.channel:hover {
		background: var(--surface-2);
	}
	.channel.on {
		background: var(--text-strong);
		border-color: var(--text-strong);
		color: var(--bg);
	}
	.channel:focus-within {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.day {
		max-width: 200px;
	}
	.day label {
		display: block;
	}
	.when {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
	}
	.note label {
		display: block;
	}
	.small {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.err,
	.over {
		color: var(--danger);
	}
	.err {
		margin: var(--space-1) 0 0;
	}
	@media (forced-colors: active) {
		.channel.on {
			outline: 3px solid;
		}
	}
</style>
