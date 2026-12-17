<script lang="ts">
	/**
	 * A change card in the helper's panel (AI helper design 5.1): one line per change with a tick
	 * box and its warning, then Confirm all, Edit and Cancel. After Confirm every line says what
	 * became of it; a line that asks first shows its question and the page's own answers.
	 */
	import { goto } from '$app/navigation';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHECK, CLOSE, INFO, WARNING } from '$lib/ui/icons';
	import type { CardRun } from './cardrun.svelte';

	let { run }: { run: CardRun } = $props();

	const uid = $props.id();
	let reason = $state('');
	let editing = $state(false);

	const count = $derived(run.lines.length);
	const heading = $derived(`Ready to apply (${count} ${count === 1 ? 'change' : 'changes'})`);
	const editable = $derived(run.lines.filter((l) => l.edit_href));
	const needsReason = $derived(run.asked?.choices.some((c) => c.needs_reason) ?? false);
	const ran = $derived(run.outcomes.length > 0 || run.state === 'interrupted');
	const over = $derived(run.state === 'cancelled' || run.state === 'expired' || run.replaced);
	// What a screen reader hears once the card has run.
	const announce = $derived.by(() => {
		if (!ran) return '';
		const kinds = run.lines.map((l) => run.words(l.n)?.kind);
		const n = (k: string) => kinds.filter((x) => x === k).length;
		const parts = [`${n('done')} done`];
		if (n('failed')) parts.push(`${n('failed')} failed`);
		if (n('not_applied')) parts.push(`${n('not_applied')} not applied`);
		if (n('unknown')) parts.push(`${n('unknown')} unknown`);
		if (run.asked) parts.push('a question is waiting');
		return parts.join(', ') + '.';
	});

	function edit() {
		if (editable.length === 1) void goto(editable[0].edit_href!);
		else editing = !editing;
	}
	async function choose(id: string) {
		await run.answer(id, reason);
		if (run.state !== 'asked') reason = '';
	}
</script>

<div role="group" class="card" class:over aria-labelledby="{uid}-h" data-testid="ask-card" data-state={run.replaced ? 'replaced' : run.state}>
	<h3 id="{uid}-h">{heading}</h3>
	<ul class="lines">
		{#each run.lines as line (line.n)}
			{@const words = run.words(line.n)}
			<li class:unprepared={!line.prepared} data-testid="card-line">
				<div class="row">
					{#if run.open && line.prepared}
						<input
							type="checkbox"
							id="{uid}-t{line.n}"
							checked={run.isTicked(line.n)}
							disabled={run.busy}
							onchange={(e) => run.tick(line.n, e.currentTarget.checked)}
						/>
						<label for="{uid}-t{line.n}">{line.text}</label>
					{:else}
						<span class="text">{line.text}</span>
					{/if}
				</div>
				{#if line.warning}
					<p class="warning">
						<Icon path={line.prepared ? WARNING : INFO} />
						<span><span class="sr-only">{line.prepared ? 'Warning: ' : 'Not prepared: '}</span>{line.warning}</span>
					</p>
				{/if}
				{#if words && words.kind !== 'asked'}
					<p class="result {words.kind}" data-testid="card-result">
						{#if words.kind === 'done'}<Icon path={CHECK} />{:else if words.kind === 'failed'}<Icon path={CLOSE} />{/if}
						<span>{words.text}</span>
						{#if words.href}<a href={words.href} class="link">{words.link ?? 'Open the page'}</a>{/if}
					</p>
				{/if}
				{#if editing && line.edit_href}
					<a class="link" href={line.edit_href} onclick={(e) => { e.preventDefault(); void goto(line.edit_href!); }}>Open the page for this change</a>
				{/if}
			</li>
		{/each}
	</ul>

	{#if run.asked}
		{@const asked = run.asked}
		<div class="asked" role="group" aria-labelledby="{uid}-q" data-testid="card-asked">
			<p id="{uid}-q" class="question">{asked.question}</p>
			{#if needsReason}
				<label class="reason"
					>Reason the client will read
					<textarea class="input" rows="2" maxlength="500" bind:value={reason}></textarea>
				</label>
			{/if}
			<div class="actions">
				{#each asked.choices as choice (choice.id)}
					<button type="button" class="btn small" disabled={run.busy} onclick={() => choose(choice.id)}>{choice.label}</button>
				{/each}
			</div>
		</div>
	{/if}

	{#if run.message}<p class="message" role="alert">{run.message}</p>{/if}
	{#if over}<p class="state">{run.stateLine}</p>{/if}

	{#if run.open}
		<div class="actions">
			<button type="button" class="btn small" disabled={!run.canConfirm || run.busy} aria-busy={run.busy} onclick={() => run.confirm()}>
				{run.busy ? 'Applying…' : 'Confirm all'}
			</button>
			{#if editable.length > 0}
				<button type="button" class="btn quiet small" disabled={run.busy} aria-expanded={editable.length > 1 ? editing : undefined} onclick={edit}>Edit</button>
			{/if}
			<button type="button" class="btn quiet small" disabled={run.busy} onclick={() => run.cancel()}>Cancel</button>
		</div>
	{:else if run.asked}
		<div class="actions">
			<button type="button" class="btn quiet small" disabled={run.busy} onclick={() => run.cancel()}>Cancel the rest</button>
		</div>
	{:else if run.busy}
		<p class="state" role="status">Applying…</p>
	{/if}
	<p class="sr-only" aria-live="polite" data-testid="card-announce">{announce}</p>
</div>

<style>
	.card {
		display: grid;
		gap: var(--space-3);
		justify-self: stretch;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-2);
	}
	.card.over {
		opacity: 0.65;
	}
	h3 {
		margin: 0;
		font-size: 1rem;
	}
	.lines {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.row {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
	}
	.row input {
		flex: none;
		margin-top: 0.25rem;
		width: 1.1rem;
		height: 1.1rem;
	}
	.unprepared .text {
		color: var(--text-2);
	}
	.warning,
	.result {
		display: flex;
		align-items: flex-start;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: var(--space-1) 0 0 0;
		color: var(--text-2);
	}
	.warning :global(svg),
	.result :global(svg) {
		flex: none;
		width: 1rem;
		height: 1rem;
		margin-top: 0.2rem;
	}
	.result.failed {
		color: var(--danger);
	}
	.result.done {
		color: var(--text);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.question,
	.message,
	.state {
		margin: 0;
	}
	.message {
		color: var(--danger);
	}
	.state {
		color: var(--text-2);
	}
	.asked {
		display: grid;
		gap: var(--space-2);
	}
	.reason {
		display: grid;
		gap: var(--space-1);
	}
	.link {
		color: inherit;
		text-decoration: underline;
	}
</style>
