<script lang="ts">
	/**
	 * AskButton: opens the helper's panel, in the top bar just before the bell. It shows only when
	 * `GET /api/assistant/status` says the helper is available to this person (never judged from
	 * their rights here). `/` opens the panel too, unless focus is in a field.
	 */
	import { guides } from '$lib/guides/run.svelte';
	import { assistant } from './instance';

	function typing(el: EventTarget | null): boolean {
		if (!(el instanceof HTMLElement)) return false;
		return el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName);
	}

	function onkeydown(e: KeyboardEvent) {
		if (!assistant.available || e.key !== '/' || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || typing(e.target)) return;
		// Not over a walk-through, or a dialog, menu or list that is open: the panel would move the
		// page under the highlight, or fight the dialog's focus trap.
		if (guides.active || document.querySelector('[data-state="open"]:is(.ui-dialog, .ui-overlay, [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"])')) return;
		e.preventDefault();
		// Already open: the cursor goes back to the question box.
		if (assistant.shown) {
			document.getElementById('ask-input')?.focus();
			return;
		}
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
