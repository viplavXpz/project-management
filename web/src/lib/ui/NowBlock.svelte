<script lang="ts">
	/**
	 * NowBlock: the answer to "what now?", and the only filled block on a page. One sentence, one
	 * line of detail, one main button, one text button. A project page may add up to two more lines
	 * (`more`), each with a quiet button. When nothing needs the person, pass no `sentence` but a
	 * plain `nothing` line instead.
	 *
	 * ```svelte
	 * <NowBlock sentence="Waiting for Kestrel to confirm the plan" detail="Due tomorrow, Thu 3 Dec"
	 *   action={{ label: 'Client said…', onclick: record }} second={{ label: 'Copy message', onclick: copy }} />
	 * <NowBlock nothing="Nothing for you. Next: Extra review, Tue 22 Dec" />
	 * ```
	 *
	 * A changed sentence (a live update) is read out once, politely. So keep one NowBlock on the
	 * page and change its props; do not swap two of them in an `{#if}`.
	 */
	import ActionButton from './ActionButton.svelte';
	import type { Action } from './types';

	let { sentence, detail, action, second, more = [], nothing, testid = 'now-block' }: {
		/** What is needed, or what is awaited. Names, not roles. */
		sentence?: string;
		/** One line: by when, or what happens then. */
		detail?: string;
		/** The page's one orange button. */
		action?: Action;
		/** One text button beside it. */
		second?: Action;
		/** At most two further lines. */
		more?: { sentence: string; detail?: string; action?: Action }[];
		/** The plain line shown instead when there is no `sentence`. */
		nothing?: string;
		testid?: string;
	} = $props();

	const id = $props.id();
	const line = $derived(sentence ?? nothing ?? '');
	// Only a change after the first render is announced, not the page's own text.
	let first: string | undefined;
	let announced = $state('');
	$effect(() => {
		if (first === undefined) first = line;
		else if (line !== first) {
			first = line;
			announced = line;
		}
	});
</script>

<p class="sr-only" role="status">{announced}</p>
{#if sentence}
	<section class="now" aria-labelledby="{id}-s" data-testid={testid}>
		<div class="row">
			<div class="text">
				<h2 id="{id}-s">{sentence}</h2>
				{#if detail}<p>{detail}</p>{/if}
			</div>
			{#if action || second}
				<div class="buttons">
					{#if action}<ActionButton {action} />{/if}
					{#if second}<ActionButton action={second} look="text" />{/if}
				</div>
			{/if}
		</div>
		{#each more.slice(0, 2) as m (m.sentence)}
			<div class="row next">
				<div class="text">
					<p class="also">{m.sentence}</p>
					{#if m.detail}<p>{m.detail}</p>{/if}
				</div>
				{#if m.action}<div class="buttons"><ActionButton action={m.action} look="quiet" /></div>{/if}
			</div>
		{/each}
	</section>
{:else if nothing}
	<p class="nothing" data-testid={testid}>{nothing}</p>
{/if}

<style>
	.now {
		background: var(--surface-1);
		border: 1px solid transparent; /* shows in forced colours */
		border-radius: var(--radius-card);
		padding: var(--space-5);
		margin: 0 0 var(--space-6);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3) var(--space-5);
	}
	.next {
		margin-top: var(--space-4);
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
	}
	.text {
		flex: 1 1 260px;
		min-width: 0;
	}
	h2 {
		margin: 0;
	}
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.also {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.nothing {
		font: var(--t-body);
		margin: 0 0 var(--space-5);
	}
	@media (max-width: 767px) {
		.now {
			padding: var(--space-4);
		}
		.buttons {
			flex: 1 1 100%;
		}
		.buttons > :global(.btn) {
			flex: 1 1 100%;
		}
	}
</style>
