<script lang="ts">
	/**
	 * Someone is calling in (design §8.3): the caller's name, company, status and last note, with
	 * Answer and Decline. Shown only in the tab that is the rep's phone: where the call card is (the
	 * bottom right of the page area; on a phone a strip on the bottom bar), with its room kept.
	 */
	import { callSpace } from './space';

	let {
		name,
		companyName,
		status,
		lastNote,
		number,
		onanswer,
		ondecline
	}: {
		name: string;
		companyName: string | null;
		status: string | null;
		lastNote: string | null;
		number: string;
		onanswer: () => void;
		ondecline: () => void;
	} = $props();
</script>

<div class="card" role="alertdialog" aria-label="Incoming call" data-testid="incoming-card" data-bottom-bar use:callSpace>
	<p class="kicker">Incoming call</p>
	<p class="who" data-testid="incoming-name">{name}</p>
	<p class="meta">
		{#if companyName}{companyName}{' · '}{/if}{number}{#if status}{' · '}{status}{/if}
	</p>
	{#if lastNote}<p class="note">{lastNote}</p>{/if}
	<div class="actions">
		<button type="button" class="btn" onclick={onanswer} data-testid="incoming-answer">Answer</button>
		<button type="button" class="btn quiet" onclick={ondecline}>Decline</button>
	</div>
</div>

<style>
	/* The bottom right of the page area: left of an open side panel or Ask panel, over the
	   phone's bottom bar (`--bottom-bar-space`). */
	.card {
		position: fixed;
		right: var(--call-right, var(--space-4));
		bottom: calc(var(--bottom-bar-space) + var(--space-4));
		width: 300px;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		box-shadow: var(--shadow-float);
		z-index: var(--z-popover);
		/* A modal dialog turns the pointer off for the rest of the page (Bits): the call keeps it. */
		pointer-events: auto;
	}
	.kicker,
	.meta,
	.note {
		font: var(--t-label);
		color: var(--text-2);
		margin: 0;
	}
	.who {
		font: var(--t-strong);
		margin: var(--space-1) 0;
	}
	.note {
		margin-top: var(--space-2);
		color: var(--text);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	@media (min-width: 1024px) {
		:global(html[data-panel]) .card {
			right: calc(var(--panel) + var(--space-4));
		}
	}
	/* The calling layout's queue column is open: the card stands at its foot, its width (R44;
	   space.ts callDock). */
	@media (min-width: 768px) {
		:global(html[data-call-dock]) .card {
			left: var(--call-dock-left);
			right: auto;
			width: var(--call-dock-width);
			bottom: var(--call-dock-bottom);
			box-shadow: none;
		}
	}
	/* A phone: a strip right on the bottom bar, the full width. */
	@media (max-width: 767px) {
		.card {
			left: 0;
			right: 0;
			bottom: var(--bottom-bar-space);
			width: auto;
			padding: var(--space-3) var(--space-4);
			border-width: 1px 0 0;
			border-radius: 0;
			box-shadow: none;
		}
		.note {
			display: -webkit-box;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			-webkit-box-orient: vertical;
			overflow: hidden;
		}
		.actions {
			margin-top: var(--space-2);
		}
		.actions .btn {
			flex: 1;
		}
	}
</style>
