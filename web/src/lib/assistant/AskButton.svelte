<script lang="ts">
	/**
	 * AskButton: opens the helper's panel, in the top bar just before the bell. It shows only when
	 * `GET /api/assistant/status` says the helper is available to this person (never judged from
	 * their rights here). `/` opens the panel too, unless focus is in a field.
	 */
	import { assistant } from './instance';

	function typing(el: EventTarget | null): boolean {
		if (!(el instanceof HTMLElement)) return false;
		return el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName);
	}

	function onkeydown(e: KeyboardEvent) {
		if (!assistant.available || e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || typing(e.target)) return;
		e.preventDefault();
		assistant.open();
	}
</script>

<svelte:window {onkeydown} />

{#if assistant.available}
	<button
		type="button"
		class="btn quiet ask"
		data-testid="ask-button"
		aria-expanded={assistant.shown}
		aria-controls="ask-panel"
		aria-keyshortcuts="/"
		onclick={() => assistant.toggle()}
	>
		Ask
	</button>
{/if}

<style>
	.ask {
		margin-inline-end: var(--space-2);
	}
</style>
