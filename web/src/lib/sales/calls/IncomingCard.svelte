<script lang="ts">
	/**
	 * Someone is calling in (design §8.3): the caller's name, company, status and last note, with
	 * Answer and Decline. Shown only in the tab that is the rep's phone.
	 */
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

<div class="card" role="alertdialog" aria-label="Incoming call" data-testid="incoming-card">
	<p class="kicker">Incoming call</p>
	<p class="who" data-testid="incoming-name">{name}</p>
	<p class="meta">
		{#if companyName}{companyName} · {/if}{number}{#if status} · {status}{/if}
	</p>
	{#if lastNote}<p class="note">{lastNote}</p>{/if}
	<div class="actions">
		<button type="button" class="btn" onclick={onanswer} data-testid="incoming-answer">Answer</button>
		<button type="button" class="btn quiet" onclick={ondecline}>Decline</button>
	</div>
</div>

<style>
	.card {
		position: fixed;
		right: var(--space-4);
		bottom: var(--space-4);
		width: 300px;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		box-shadow: var(--shadow-float);
		z-index: var(--z-popover);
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
</style>
