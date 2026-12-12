<script lang="ts">
	import { CORRECTION_HELP } from '$lib/help/links';
	import { formatInstant } from '$lib/format';
	import { dayText, viaPhrase } from '$lib/project/history';
	import type { Channel } from '$lib/project/types';
	import { actionLabel } from './labels';
	import type { AuditRowView } from './types';

	let { row }: { row: AuditRowView } = $props();

	const data = $derived((row.data ?? {}) as Record<string, unknown>);
	const label = $derived(actionLabel(row.action, data));
	const recorded = $derived(row.on_behalf ?? null);
	const who = $derived(row.actor?.name ?? 'System');
	/** A free-text note on the entry itself, shown as text (the recorded note has its own quote). */
	const note = $derived(typeof data.note === 'string' ? data.note : null);
	/** The target's page, where one exists. */
	const href = $derived(
		row.project ? `/projects/${row.project.id}` : row.target_type === 'job' ? '/settings/health' : null
	);
	const detailText = $derived(JSON.stringify(row.data ?? {}, null, 2));

	// The whole row opens the entry's details; the label is the button for the keyboard.
	let open = $state(false);
	function press(event: MouseEvent) {
		if ((event.target as HTMLElement).closest('a, button, pre') || getSelection()?.toString()) return;
		open = !open;
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<tr data-testid="audit-row" data-action={row.action} class:recorded={!!recorded} class:open onclick={press}>
	<td class="when" data-label="When">
		<time datetime={row.at}>{formatInstant(row.at)}</time>
	</td>
	<td data-label="Who">
		<span class="who">{who}</span>
		{#if row.preview_of}
			<span class="tag" data-testid="audit-preview">previewing</span>
		{/if}
		{#if row.via_assistant}
			<span class="tag" data-testid="audit-via-assistant">via the AI helper</span>
		{/if}
	</td>
	<td class="what" data-label="What">
		<button type="button" class="label tap" aria-expanded={open} aria-controls="audit-{row.id}" data-testid="audit-label" onclick={() => (open = !open)}>{label}</button>
		{#if recorded}
			<p class="recorded" data-testid="audit-recorded">
				<strong>Recorded for the client</strong>,
				{viaPhrase(recorded.via as Channel)}, agreed {dayText(recorded.agreed_on)}{#if row.actor}, by {row.actor.name}{/if}
			</p>
			<blockquote class="note" data-testid="audit-recorded-note">{recorded.note}</blockquote>
			<p class="correct">
				<a class="tap" href={CORRECTION_HELP} data-testid="audit-correct-link"
					>Recorded by mistake? How to correct it</a
				>
			</p>
		{/if}
		{#if note}
			<blockquote class="note">{note}</blockquote>
		{/if}
		<div id="audit-{row.id}" hidden={!open} data-testid="audit-details">
			<p class="key"><code>{row.action}</code></p>
			<pre>{detailText}</pre>
		</div>
	</td>
	<td data-label="Project">
		{#if row.project}
			{#if href}<a class="tap" {href}>{row.project.name}</a>{:else}{row.project.name}{/if}
		{:else if href}
			<a class="tap" {href}>Open</a>
		{:else}
			<span class="muted">Studio</span>
		{/if}
	</td>
</tr>

<style>
	td {
		padding: var(--space-3);
		vertical-align: top;
		border-top: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.when {
		white-space: nowrap;
		color: var(--text-2);
	}
	.tag {
		font: var(--t-label);
		color: var(--text-2);
		margin-left: var(--space-2);
	}
	tr {
		cursor: pointer;
	}
	tr:hover {
		background: var(--surface-1);
	}
	.label {
		padding: 0;
		border: 0;
		background: none;
		font: var(--t-strong);
		color: var(--text-strong);
		text-align: left;
		cursor: pointer;
	}
	.recorded {
		margin: var(--space-1) 0 0;
		color: var(--text-2);
	}
	.recorded strong {
		color: var(--text-strong);
	}
	.note {
		margin: var(--space-2) 0 0;
		padding: var(--space-2) var(--space-3);
		border-left: 3px solid var(--text-strong);
		background: var(--surface-2);
		white-space: pre-wrap;
	}
	.correct {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		font-weight: 400;
	}
	pre {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		background: var(--surface-2);
		padding: var(--space-3);
		border-radius: var(--radius-input);
		max-height: 18rem;
		overflow: auto;
	}
	.key {
		margin: var(--space-2) 0;
	}
	.muted {
		color: var(--text-2);
		margin-left: var(--space-1);
	}
	/* A small screen: what happened first, then when, who and where in one line. */
	@media (max-width: 899px) {
		tr {
			display: grid;
			grid-template-columns: auto auto minmax(0, 1fr);
			gap: 0 var(--space-3);
			border-bottom: 1px solid var(--border);
			padding: var(--space-3) 0;
		}
		td {
			border-top: 0;
			padding: 0;
		}
		.what {
			grid-row: 1;
			grid-column: 1 / -1;
		}
		.label {
			min-height: 28px;
		}
		/* The project's name has a line of its own: a name never breaks one letter to a line. */
		td:last-child {
			grid-column: 1 / -1;
			overflow-wrap: break-word;
		}
	}
</style>
