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
		row.project ? `/projects/${row.project.id}` : row.target_type === 'job' ? '/admin/jobs' : null
	);
	const detailText = $derived(JSON.stringify(row.data ?? {}, null, 2));
</script>

<tr data-testid="audit-row" data-action={row.action} class:recorded={!!recorded}>
	<td class="when" data-label="When">
		<time datetime={row.at}>{formatInstant(row.at)}</time>
	</td>
	<td data-label="Who">
		<span class="who">{who}</span>
		{#if row.preview_of}
			<span class="tag" data-testid="audit-preview">previewing</span>
		{/if}
	</td>
	<td class="what" data-label="What">
		<span class="label" data-testid="audit-label">{label}</span>
		{#if recorded}
			<p class="recorded" data-testid="audit-recorded">
				<strong>Recorded for the client</strong>
				· {viaPhrase(recorded.via as Channel)} · agreed {dayText(recorded.agreed_on)}{#if row.actor}
					· by {row.actor.name}{/if}
			</p>
			<blockquote class="note" data-testid="audit-recorded-note">{recorded.note}</blockquote>
			<p class="correct">
				<a href={CORRECTION_HELP} data-testid="audit-correct-link"
					>Recorded by mistake? How to correct it</a
				>
			</p>
		{/if}
		{#if note}
			<blockquote class="note">{note}</blockquote>
		{/if}
		<details>
			<summary>Details</summary>
			<p class="key"><code>{row.action}</code></p>
			<pre>{detailText}</pre>
		</details>
	</td>
	<td data-label="Project">
		{#if row.project}
			{#if href}<a {href}>{row.project.code}</a>{:else}{row.project.code}{/if}
			<span class="muted">{row.project.name}</span>
		{:else if href}
			<a {href}>Open</a>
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
		font-size: 0.8rem;
		padding: 1px var(--space-2);
		border: 1px solid var(--border);
		border-radius: 999px;
		color: var(--text-2);
		margin-left: var(--space-2);
	}
	.label {
		font-weight: 600;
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
		border-left: 3px solid var(--accent);
		background: var(--surface-2);
		white-space: pre-wrap;
	}
	.correct {
		margin: var(--space-1) 0 0;
		font-size: 0.9rem;
	}
	details {
		margin-top: var(--space-2);
	}
	summary {
		cursor: pointer;
		color: var(--text-2);
		padding: var(--space-1) 0;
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
		margin: 0 0 var(--space-2);
	}
	.muted {
		color: var(--text-2);
		margin-left: var(--space-1);
	}
	@media (max-width: 899px) {
		tr {
			display: block;
			border: 1px solid var(--border);
			border-radius: var(--radius-card, 8px);
			margin-bottom: var(--space-3);
			padding: var(--space-2) 0;
		}
		td {
			display: block;
			border-top: 0;
			padding: var(--space-1) var(--space-3);
		}
		td::before {
			content: attr(data-label);
			display: block;
			font-size: 0.8rem;
			color: var(--text-2);
		}
	}
</style>
