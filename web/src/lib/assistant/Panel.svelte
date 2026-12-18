<script lang="ts">
	/**
	 * Panel: the helper's chat (AI helper design 5.1). A side panel beside the page from 1024 px
	 * (the page moves over, like the kit's side panel), a bottom sheet on a phone. It lives in the
	 * app layout, so it stays open and keeps its conversation across pages.
	 */
	import { page } from '$app/state';
	import { tick } from 'svelte';
	import { guides } from '$lib/guides/run.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE } from '$lib/ui/icons';
	import { markPanelOpen } from '$lib/ui/dialog-flag';
	import Card from './Card.svelte';
	import { pageContext } from './context';
	import { OPENING, examples } from './examples';
	import { assistant } from './instance';

	const context = $derived(
		pageContext({
			// Route groups (`(app)`, `settings/(admin)`) are not part of the address.
			route: page.route.id?.replace(/\/\([^/]+\)/g, '') || null,
			params: page.params,
			data: page.data,
			who: page.data.me
		})
	);
	// The store asks for the page when a question goes out; the walk-through starts here.
	$effect(() => {
		assistant.bind({ context: () => context, startGuide: (id) => guides.start(id) });
	});

	// What to try, from the person's own rights.
	const tries = $derived(examples((page.data.me as { studio_caps?: string[] } | null | undefined)?.studio_caps));

	let input = $state<HTMLTextAreaElement>();
	let log = $state<HTMLElement>();
	let text = $state('');

	// Opening puts the cursor in the question box; the page moves over from 1024 px.
	$effect(() => {
		if (!assistant.shown) return;
		void tick().then(() => input?.focus({ preventScroll: true }));
		if (!window.matchMedia('(min-width: 1024px)').matches) return;
		// Counted with a side panel's (closing one never clears the other's).
		return markPanelOpen();
	});

	// New words scroll into view.
	$effect(() => {
		void assistant.turns.length;
		void assistant.busy;
		void tick().then(() => log?.scrollTo({ top: log.scrollHeight }));
	});

	function close() {
		assistant.close();
		// Back to the Ask button the person can see; on a phone Ask lives in More, so to More.
		const shown = (e: HTMLElement) => e.getClientRects().length > 0;
		const ask = [...document.querySelectorAll<HTMLElement>('[data-testid="ask-button"]')].find(shown);
		const more = [...document.querySelectorAll<HTMLElement>('[data-testid="bottom-bar-more"]')].find(shown);
		(ask ?? more ?? document.getElementById('main'))?.focus();
	}

	async function submit(e?: Event) {
		e?.preventDefault();
		const q = text;
		if (!q.trim() || assistant.busy) return;
		text = '';
		const sent = await assistant.send(q);
		// A question that could not go keeps its words for another try.
		if (!sent && !text) text = q;
		input?.focus({ preventScroll: true });
	}

	/** An example goes into the box, to send as it is or change first. */
	function tryIt(example: string) {
		text = example;
		input?.focus({ preventScroll: true });
	}

	function onkey(e: KeyboardEvent) {
		if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) void submit(e);
	}

	function escape(e: KeyboardEvent) {
		if (e.key !== 'Escape' || e.defaultPrevented || !assistant.shown) return;
		if (document.querySelector('[data-state="open"]:is([role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"])')) return;
		close();
	}
</script>

<svelte:window onkeydown={escape} />

{#if assistant.shown}
	<aside id="ask-panel" class="ask-panel" aria-labelledby="ask-title" data-testid="ask-panel">
		<div class="head">
			<h2 id="ask-title" tabindex="-1">Ask</h2>
			<button type="button" class="btn icon" aria-label="Close Ask" onclick={close}><Icon path={CLOSE} /></button>
		</div>
		<p class="here" data-testid="ask-here">You're on {context.title}</p>
		<!-- A scrolling log is reached by Tab, so the keyboard can scroll it. -->
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div class="log" bind:this={log} role="log" aria-label="Conversation" tabindex="0">
			{#if assistant.turns.length === 0}
				<div class="empty" data-testid="ask-empty">
					<p>{OPENING}</p>
					{#if tries.length > 0}
						<p class="try-head">Try:</p>
						<ul class="tries">
							{#each tries as example (example)}
								<li><button type="button" class="btn quiet small try" onclick={() => tryIt(example)}>{example}</button></li>
							{/each}
						</ul>
					{/if}
				</div>
			{/if}
			{#each assistant.turns as turn (turn.id)}
				<div class="turn {turn.role}" data-role={turn.role} class:failed={turn.failed}>
					<p>{turn.text}</p>
					{#if turn.guide}
						<button type="button" class="btn quiet small" data-testid="ask-show-me" onclick={() => assistant.showMe(turn.guide!.id)}>
							Show me
							<span class="sr-only">: {turn.guide.title}</span>
						</button>
					{/if}
					{#if turn.card}<Card run={turn.card} />{/if}
					{#if turn.draft && assistant.changedSince(turn)}
						<!-- One project, one draft: the newest answer about it hands it over. -->
						<p class="since" data-testid="ask-draft-since">Updated below.</p>
					{:else if turn.draft}
						{#if turn.onPage}<p class="since" data-testid="ask-draft-on-page">The page shows it now.</p>{/if}
						<!-- The hand-over: the Create screen opens the draft by its id. Nothing is made before Create there. -->
						<a class="btn small" href={turn.draft.href} data-testid="ask-draft" onclick={() => assistant.close()}>
							{turn.draft.missing.length > 0 ? 'Open the draft' : 'Review and create'}
						</a>
					{/if}
				</div>
			{/each}
			{#if assistant.busy}<p class="thinking" role="status">Thinking…</p>{/if}
		</div>
		<form class="foot" onsubmit={submit}>
			<label class="sr-only" for="ask-input">Your question</label>
			<textarea
				id="ask-input"
				class="input"
				rows="2"
				maxlength="4000"
				placeholder="Ask a question or describe a change"
				bind:this={input}
				bind:value={text}
				onkeydown={onkey}
			></textarea>
			<button type="submit" class="btn" aria-disabled={assistant.busy || !text.trim() ? 'true' : undefined}>Send</button>
		</form>
	</aside>
{/if}

<style>
	.ask-panel {
		position: fixed;
		inset: 0 0 0 auto;
		z-index: var(--z-panel);
		width: var(--panel);
		max-width: 100%;
		display: flex;
		flex-direction: column;
		background: var(--surface-1);
		color: var(--text);
		border-left: 1px solid var(--border);
		overflow-wrap: anywhere;
	}
	.head {
		flex: none;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-3) var(--space-2) var(--space-5);
	}
	.head h2 {
		margin: 0;
	}
	.head h2:focus {
		outline: none;
	}
	.here {
		flex: none;
		margin: 0;
		padding: 0 var(--space-5) var(--space-3);
		color: var(--text-2);
		border-bottom: 1px solid var(--border);
	}
	.log {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-4) var(--space-5);
	}
	.empty,
	.thinking {
		margin: 0;
		color: var(--text-2);
	}
	.empty {
		display: grid;
		gap: var(--space-2);
	}
	.empty p {
		margin: 0;
	}
	.tries {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.try {
		text-align: left;
		white-space: normal;
		height: auto;
	}
	.turn {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
		max-width: 92%;
	}
	.turn p {
		margin: 0;
		white-space: pre-wrap;
	}
	.turn .since {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.turn.user {
		align-self: flex-end;
		justify-items: end;
		padding: var(--space-2) var(--space-3);
		border-radius: var(--radius-input);
		background: var(--surface-2);
	}
	.turn.failed p {
		color: var(--danger);
	}
	.foot {
		flex: none;
		display: grid;
		grid-template-columns: 1fr auto;
		align-items: end;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-5) calc(var(--space-3) + env(safe-area-inset-bottom));
		border-top: 1px solid var(--border);
	}
	.foot textarea {
		resize: none;
	}
	/* A phone: a bottom sheet over the page. */
	@media (max-width: 767px) {
		.ask-panel {
			inset: auto 0 0 0;
			width: 100%;
			height: min(75dvh, 36rem);
			border-left: 0;
			border-top: 1px solid var(--border);
			border-radius: 12px 12px 0 0;
			box-shadow: 0 -8px 24px rgb(0 0 0 / 0.4);
		}
		.head,
		.here,
		.log,
		.foot {
			padding-inline: var(--space-4);
		}
	}
</style>
