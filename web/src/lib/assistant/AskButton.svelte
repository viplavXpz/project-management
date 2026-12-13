<script lang="ts" module>
	import { keyStandsBack } from '$lib/ui/stand-back';
	import { assistant } from './instance';

	function typing(el: EventTarget | null): boolean {
		if (!(el instanceof HTMLElement)) return false;
		return el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName);
	}

	function onAskKey(e: KeyboardEvent) {
		if (!assistant.available || e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || typing(e.target)) return;
		// Not over a walk-through, or a dialog, menu or list that is open: the panel would move the
		// page under the highlight, or fight the dialog's focus trap.
		if (keyStandsBack()) return;
		e.preventDefault();
		// Already open: the cursor goes back to the question box.
		if (assistant.shown) {
			document.getElementById('ask-input')?.focus();
			return;
		}
		assistant.open();
	}
</script>

<script lang="ts">
	import Icon from '$lib/ui/Icon.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { ASK, SPARKLES } from '$lib/ui/icons';
	/**
	 * AskButton: opens the helper's panel, in the top bar just before the bell, or as a row of the
	 * sidebar's foot (`row`; `folded`: the icon, with "Ask" as its name and tooltip). It shows only
	 * when `GET /api/assistant/status` says the helper is available to this person (never judged
	 * from their rights here). `/` opens the panel too, unless focus is in a field.
	 */
	import { holdListener } from '$lib/ui/shared-listener';

	let {
		row = false,
		folded = false,
		onbeforeopen
	}: {
		row?: boolean;
		folded?: boolean;
		/** Runs before the panel opens (the More sheet closes itself first, so the panel is not
		 *  under a modal sheet and its question box gets the focus, not More). */
		onbeforeopen?: () => void;
	} = $props();

	async function press() {
		if (assistant.shown || !onbeforeopen) {
			assistant.toggle();
			return;
		}
		onbeforeopen();
		// Two frames: the sheet is gone and has given the focus back before the panel takes it.
		await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
		assistant.open();
	}

	// The `/` shortcut, added once however many Ask buttons are mounted (the foot, More, the kit).
	$effect(() => holdListener(window, 'keydown', onAskKey as EventListener));
</script>

{#if assistant.available && row}
	<Tooltip text="Ask" side="right" delay={200} disabled={!folded} triggerProps={{ onclick: () => void press() }}>
		{#snippet children({ props })}
			<button
				type="button"
				{...props}
				class="ui-navrow"
				class:folded
				aria-label="Ask"
				data-testid="ask-button"
				aria-expanded={assistant.shown}
				aria-controls="ask-panel"
				aria-keyshortcuts="/"
			>
				<span class="ui-navrow__icon"><Icon path={SPARKLES} size={19} /></span>
				<span class="ui-navrow__label">Ask</span>
			</button>
		{/snippet}
	</Tooltip>
{:else if assistant.available}
	<!-- A quiet link-like button, not an outlined one: it must not compete with the page's orange action. -->
	<button
		type="button"
		class="btn text ask"
		data-testid="ask-button"
		aria-label="Ask the helper"
		title="Ask the helper"
		aria-expanded={assistant.shown}
		aria-controls="ask-panel"
		aria-keyshortcuts="/"
		onclick={() => assistant.toggle()}
	>
		<span class="icon"><Icon path={ASK} /></span><span class="word">Ask the helper</span>
	</button>
{/if}

<style>
	.ask {
		margin-inline-end: var(--space-2);
	}
	.icon {
		display: none;
	}
	/* A phone's top bar has no room for the word: the bubble keeps a full touch size, and the
	   word stays for screen readers. */
	@media (max-width: 767px) {
		.ask {
			min-width: var(--hit);
			padding: 0;
			justify-content: center;
			margin-inline-end: 0;
		}
		.icon {
			display: inline-flex;
		}
		.word {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip: rect(0 0 0 0);
			white-space: nowrap;
		}
	}
</style>
