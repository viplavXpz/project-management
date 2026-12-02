<script lang="ts">
	/**
	 * The studio asks for another date (or to take a step off the plan). Yes and No weigh the same:
	 * neither is the orange button. Yes to a new date is one tap. No opens one optional field, so
	 * the studio can be told why, and its button says what stays.
	 */
	import { rowDay } from '$lib/format';
	import type { NeedItem } from '$lib/home/types';
	import type { DateChange } from '$lib/project/types';
	import { changeAnswers } from './words';

	let { change, need, today, ready, busy, blocked = false, onanswer }: {
		change: DateChange;
		need: NeedItem;
		today: string;
		/** The page's script runs. */
		ready: boolean;
		busy: boolean;
		/** Yes has to wait for the plan (someone else confirms it); No does not. */
		blocked?: boolean;
		onanswer: (approve: boolean, note: string) => void;
	} = $props();

	const uid = $props.id();
	const words = $derived(changeAnswers(change, today));
	let declining = $state(false);
	let note = $state('');
	let field: HTMLInputElement | undefined = $state();
	$effect(() => {
		if (declining) field?.focus();
	});
</script>

{#if change.kind === 'move'}
	<p>It is {rowDay(change.from_date, today)} now.</p>
{:else if change.kind === 'remove'}
	<p>It is agreed for {rowDay(change.from_date, today)}. If you say yes, the studio sends you the new plan to confirm.</p>
{:else}
	<p>It is agreed for {rowDay(change.from_date, today)}. If you say yes, that date goes and the studio sends you the new plan to confirm.</p>
{/if}
<p class="why">“{change.reason}”</p>
{#if need.can_finish}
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
				<button type="submit" class="btn quiet" aria-disabled={busy ? 'true' : undefined}>{words.no}</button>
				<button type="button" class="btn text" onclick={() => (declining = false)}>Back</button>
			</div>
		</form>
	{:else}
		<div class="two">
			{#if !blocked}
				<button type="button" class="btn quiet" disabled={!ready} aria-disabled={busy ? 'true' : undefined} onclick={() => onanswer(true, '')}
					>{words.yes}</button
				>
			{/if}
			<button type="button" class="btn quiet" disabled={!ready} aria-disabled={busy ? 'true' : undefined} onclick={() => (declining = true)}
				>{words.no}</button
			>
		</div>
	{/if}
{/if}

<style>
	p {
		margin: 0;
	}
	.why {
		overflow-wrap: anywhere;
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
