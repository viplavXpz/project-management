<script lang="ts">
	/**
	 * SaveBar: the one Save for a settings page (ruling 11). One behaviour everywhere:
	 *   1. nothing has changed: the button is greyed and the line says "Nothing has changed";
	 *   2. something has changed: the button is orange and the line says "You have unsaved changes";
	 *   3. while it saves: "Saving";
	 *   4. once saved: "Saved" (until the next change).
	 *
	 * USAGE. Put it as the last thing inside the page's <form>, and pass what the page already
	 * knows. The page keeps its own submit handler; the bar only draws the state.
	 *
	 * ```svelte
	 * <form onsubmit={save}>
	 *   ...fields...
	 *   <SaveBar dirty={changed} busy={m.busy} saved={justSaved} />
	 * </form>
	 * ```
	 * - `dirty`  (required): true while the form differs from what is stored.
	 * - `busy`   true while the save is going on.
	 * - `saved`  true after a save has worked; the bar turns it off itself at the next change, but
	 *            the page should set it false when it starts a save and true when it succeeds.
	 * - `onsave` give it only when there is no <form> (then the button is type="button");
	 *            with a <form> leave it out and the button submits the form.
	 * - `label`  the button's word, "Save" by default ("Save changes", "Save and close").
	 * - `ondiscard` shows a quiet "Undo changes" while something has changed.
	 * - children: any extra buttons for the foot (they sit before the Save button).
	 *
	 * A greyed Save is `aria-disabled` (still focusable, so a person who tabs to it hears why); a
	 * press does nothing then. The bar sticks to the foot of the page, standing on what is fixed at
	 * the window's foot (`--page-bottom`: the phone's bottom bar, the call strip); on a phone only
	 * while something has changed or is saving, else it waits at the form's end. Just after a save
	 * it stays stuck ("Saved" in sight, the pressed button where it was) until focus leaves the bar
	 * or the person scrolls (round 3, ux 5: it jumped to the form's end, out of view). It sits in the
	 * page's flow, so it reserves its own height: it never covers the last field, and it tells the
	 * browser how much room it takes (`scroll-padding-bottom`), so a focused field stops above it.
	 * Toasts lift over it (`data-bottom-bar`). While `dirty`, leaving the page (a link, Back, a
	 * reload) asks "Leave without saving?" first (`unsaved.svelte.ts`).
	 */
	import type { Snippet } from 'svelte';
	import { useUnsaved } from './unsaved.svelte';

	let {
		dirty,
		busy = false,
		saved = false,
		onsave,
		label = 'Save',
		ondiscard,
		children,
		testid = 'save-bar'
	}: {
		dirty: boolean;
		busy?: boolean;
		saved?: boolean;
		onsave?: () => void;
		label?: string;
		ondiscard?: () => void;
		children?: Snippet;
		testid?: string;
	} = $props();

	const phase = $derived<'saving' | 'dirty' | 'saved' | 'clean'>(busy ? 'saving' : dirty ? 'dirty' : saved ? 'saved' : 'clean');
	const line = $derived(
		{ saving: 'Saving', dirty: 'You have unsaved changes', saved: 'Saved', clean: 'Nothing has changed' }[phase]
	);
	const greyed = $derived(phase === 'clean' || phase === 'saved' || phase === 'saving');

	// 1.1: a settings page with unsaved changes asks before a link, Back or a reload loses them.
	useUnsaved(() => dirty && !busy, 'Your changes on this page are not saved yet.');

	// A save that has just worked keeps the bar where it was, until focus leaves it or the page scrolls.
	let held = $state(false);
	// A change or a save was seen since the last "Saved" (a page may pass through "clean" between them).
	let pending = false;
	$effect(() => {
		const now = phase;
		if (now === 'saving' || now === 'dirty') pending = true;
		if (now !== 'saved') {
			held = false;
			return;
		}
		if (pending) held = true;
		pending = false;
	});
	$effect(() => {
		if (!held) return;
		const release = () => (held = false);
		window.addEventListener('scroll', release, { passive: true, once: true });
		return () => window.removeEventListener('scroll', release);
	});
	let bar: HTMLDivElement | undefined = $state();
	function focusout(e: FocusEvent) {
		const to = e.relatedTarget as Node | null;
		if (held && !(to && bar?.contains(to))) held = false;
	}

	let height = $state(0);
	$effect(() => {
		const root = document.documentElement;
		root.style.scrollPaddingBottom = `calc(${height + 8}px + var(--page-bottom))`;
		return () => {
			root.style.scrollPaddingBottom = '';
		};
	});
</script>

<div
	class="save-bar"
	role="group"
	aria-label="Save"
	data-bottom-bar
	data-state={phase}
	data-held={held ? '' : undefined}
	data-testid={testid}
	bind:this={bar}
	bind:offsetHeight={height}
	onfocusout={focusout}
>
	<p class="line" role="status" aria-live="polite" data-testid="{testid}-line">{line}</p>
	<div class="buttons">
		{@render children?.()}
		{#if ondiscard && phase === 'dirty'}
			<button type="button" class="btn quiet" onclick={() => ondiscard?.()}>Undo changes</button>
		{/if}
		<button
			type={onsave ? 'button' : 'submit'}
			class="btn"
			aria-disabled={greyed ? 'true' : undefined}
			data-testid="{testid}-button"
			onclick={(e) => {
				if (greyed) e.preventDefault();
				else onsave?.();
			}}>{busy ? 'Saving' : label}</button
		>
	</div>
</div>

<style>
	.save-bar {
		position: sticky;
		bottom: var(--page-bottom);
		z-index: var(--z-sticky);
		display: flex;
		flex: 1 1 100%;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-6);
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
		background: var(--bg);
	}
	.line {
		margin: 0;
		min-width: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.save-bar[data-state='dirty'] .line {
		color: var(--text-strong);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-left: auto;
	}
	/* A phone: one line, the words at the left and the buttons at the right (UI audit 23 Dec: two
	   rows took a fifth of the screen over the bottom bar, even with nothing to save). */
	@media (max-width: 767px) {
		.save-bar {
			flex-wrap: nowrap;
			padding: var(--space-2) 0;
		}
		.line {
			flex: 1 1 auto;
		}
		.buttons {
			flex: none;
			flex-wrap: nowrap;
		}
		/* Up over the page only while something has changed (UI round 2, no. 15: "Nothing has
		   changed" covered the page above the bottom bar all the time); otherwise it waits at the
		   form's end. "Saved" stays up while it is held (above). */
		.save-bar:is([data-state='clean'], [data-state='saved']:not([data-held])) {
			position: static;
		}
	}
	/* 400% zoom or a laptop's short window: a stuck bar would eat the page (as ActionBar). */
	@media (max-height: 479px) {
		.save-bar {
			position: static;
		}
	}
</style>
