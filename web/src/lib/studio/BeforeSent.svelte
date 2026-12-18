<!--
	"Before the client sees it": on top of the page while the plan is not with the client. What is
	ready is ticked, what is missing has its button, and the last line sends the plan (the page's one
	main button then). Why it was refused is said right under it.
-->
<script lang="ts">
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { STATUS_SHAPE } from '$lib/ui/icons';
	import type { BeforeAction, BeforeItem } from './left-to-do';

	let { client, items, everSent, maySend, canSend, told, message, ready, busy, onact, onsend }: {
		client: string;
		items: BeforeItem[];
		/** The client has had a plan before: this is a change to it. */
		everSent: boolean;
		/** This person may send it. */
		maySend: boolean;
		/** There is something to send. */
		canSend: boolean;
		/** Who is told, and how. */
		told: string;
		/** Why it could not be sent. */
		message: string;
		ready: boolean;
		busy: boolean;
		onact: (action: BeforeAction, milestoneId?: string) => void;
		onsend: () => void;
	} = $props();
</script>

{#snippet mark(done: boolean)}
	{@const s = STATUS_SHAPE[done ? 'done' : 'not_started']}
	<svg class:done width="16" height="16" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
		{#if s.line}<path d={s.line} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />{/if}
	</svg>
	<span class="sr-only">{done ? 'Done: ' : 'To do: '}</span>
{/snippet}

<section aria-labelledby="before-h" data-testid="before-sent">
	<h2 id="before-h">Before {client} sees {everSent ? 'the change' : 'it'}</h2>
	<ul role="list">
		{#each items as i (i.key)}
			<li data-testid="before-item" data-key={i.key} data-done={i.done ? 'true' : 'false'}>
				{@render mark(i.done)}
				<div>
					<strong>{i.title}</strong>
					{#if i.fact}<p>{i.fact}</p>{/if}
				</div>
				{#if i.action}
					{@const a = i.action}
					<button type="button" class="btn quiet small" disabled={!ready} onclick={() => onact(a.kind, a.milestoneId)}>{a.label}</button>
				{/if}
			</li>
		{/each}
		{#if maySend && canSend}
			<li>
				{@render mark(false)}
				<div>
					<strong>{everSent ? 'Send the new plan' : 'Send the plan'}</strong>
					<p>{told}</p>
				</div>
				<button type="button" class="btn" data-guide="send-plan" disabled={!ready} aria-disabled={busy ? 'true' : undefined} onclick={onsend}>{everSent ? 'Send the new plan' : 'Send plan'}</button>
			</li>
		{/if}
	</ul>
	{#if message}<div class="why"><FormMessage {message} /></div>{/if}
</section>

<style>
	section {
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	h2 {
		display: flex;
		align-items: center;
		min-height: 44px;
		margin: 0;
		padding: 0 var(--space-4);
		font: var(--t-head);
		color: var(--text-strong);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: 16px minmax(0, 1fr) auto;
		align-items: center;
		gap: 0 var(--space-3);
		padding: var(--space-2) var(--space-4);
		border-top: 1px solid var(--border);
	}
	svg {
		color: var(--text-2);
	}
	svg.done {
		color: var(--success);
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.why {
		padding: 0 var(--space-4) var(--space-3);
	}
	@media (max-width: 767px) {
		li {
			padding: var(--space-3);
		}
		li > .btn {
			grid-column: 1 / -1;
			margin-top: var(--space-2);
		}
	}
</style>
