<!--
	The second review on a phone: one change at a time under the picture, which shows the change's item and
	frame (spec 5, M5, M10). "Looks good" shows its tick for a moment and moves on; "Not yet" stays and opens
	the text field, and the next change comes after Add. A change not made yet is one of them ("Fine without
	it" / "Still want it"). Dots show what was answered.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_LEFT, CHEVRON_RIGHT } from '$lib/ui/icons';
	import { notMadeText, type Change } from './room-rules';
	import VerdictButtons from './VerdictButtons.svelte';

	let { changes, at = $bindable(0), projectId, mayAnswer, onshow, onnotyet, onfine, onchangeanswer, allGoodFor, onallgood, onanswered, onall }: {
		changes: Change[];
		at?: number;
		projectId: string;
		mayAnswer: boolean;
		/** This change is on the screen: show it on the picture and remember it was looked at. */
		onshow: (c: Change) => void;
		onnotyet: (id: string) => void;
		onfine: (id: string, on: boolean) => void;
		onchangeanswer?: (c: Change) => Promise<string>;
		/** The unanswered changes of an item that may be answered together (S8). */
		allGoodFor: (item: string) => string[];
		onallgood: (ids: string[]) => Promise<void>;
		onanswered: () => void;
		onall: () => void;
	} = $props();

	const index = $derived(Math.min(at, Math.max(0, changes.length - 1)));
	const c = $derived(changes[index]);
	const together = $derived(c ? allGoodFor(c.item) : []);
	const shownId = $derived(c?.id);
	$effect(() => {
		if (shownId) untrack(() => onshow(c));
	});

	export function next() {
		at = Math.min(changes.length - 1, index + 1);
	}
	function answered() {
		const id = c.id;
		const open = c.answer === null;
		onanswered();
		// A given answer is seen before the next one slides in; taking one back stays here.
		if (open) setTimeout(() => changes[index]?.id === id && next(), 300);
	}
</script>

{#if c}
	<section class="step" aria-labelledby="step-title" data-testid="change-stepper">
		<div class="top">
			<h2 id="step-title">Change {index + 1} of {changes.length}</h2>
			<button type="button" class="btn icon" aria-label="Previous change" aria-disabled={index === 0 ? 'true' : undefined} onclick={() => (at = Math.max(0, index - 1))}><Icon path={CHEVRON_LEFT} /></button>
			<button type="button" class="btn icon" aria-label="Next change" aria-disabled={index === changes.length - 1 ? 'true' : undefined} onclick={next}><Icon path={CHEVRON_RIGHT} /></button>
		</div>
		{#if changes.length <= 30}
			<p class="dots" aria-hidden="true">
				{#each changes as x, i (x.id)}<span class:here={i === index} class:answered={x.answer !== null}></span>{/each}
			</p>
		{/if}
		<p class="words" aria-live="polite">{c.body}</p>
		<p class="meta" class:warn={!c.made}>{c.item}{c.made ? (c.back ? '. Sent back' : '') : `. ${notMadeText(c)}`}</p>
		{#if mayAnswer && !c.back}
			{#key c.id}
				<VerdictButtons {projectId} change={c} {onnotyet} {onfine} {onchangeanswer} onanswered={answered} />
			{/key}
		{/if}
		{#if together.length > 0}
			<button type="button" class="btn text all" onclick={() => onallgood(together)} data-testid="all-good">All {together.length} on {c.item} look good</button>
		{/if}
		<button type="button" class="btn text all" onclick={onall} data-testid="see-all">See them all</button>
	</section>
{/if}

<style>
	.step {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-4) var(--space-4);
	}
	.top {
		display: flex;
		align-items: center;
	}
	h2 {
		flex: 1;
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.dots {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		margin: 0;
	}
	.dots span {
		width: 8px;
		height: 8px;
		border: 1px solid var(--control-line);
		border-radius: 50%;
	}
	.dots .answered {
		background: var(--text-strong);
	}
	.dots .here {
		outline: 2px solid var(--text-strong);
		outline-offset: 1px;
	}
	.words {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		hyphens: manual;
	}
	.meta {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.warn {
		color: var(--warning);
	}
	.all {
		justify-self: start;
		padding-left: 0;
	}
</style>
