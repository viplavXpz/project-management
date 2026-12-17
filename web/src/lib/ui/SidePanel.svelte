<script lang="ts">
	/**
	 * SidePanel: one thing of a list, read and edited beside the list. From 1024 px it is not
	 * modal: the page moves over and stays usable, and pressing another row swaps the content.
	 * Below that it is a full-screen sheet. One per page, with `usePanel()` for its state.
	 *
	 * ```svelte
	 * <SidePanel key={milestone ? panel.id : null} title={milestone?.name ?? ''} onclose={panel.close}>
	 *   ...
	 *   {#snippet footer()}<button class="btn" type="submit" form="m">Save milestone</button>{/snippet}
	 * </SidePanel>
	 * ```
	 *
	 * Focus goes to the title on open and back to the row on close; Escape closes.
	 */
	import { Dialog } from 'bits-ui';
	import { tick, type Snippet } from 'svelte';
	import { holdFlag, markDialogOpen, markPanelOpen } from './dialog-flag';
	import Icon from './Icon.svelte';
	import { CHEVRON_LEFT, CLOSE } from './icons';

	let { key, title, onclose, children, footer, testid = 'side-panel', backLabel, overlay = false }: {
		/** What is open (its id); null is closed. Another key swaps the content. */
		key: string | null;
		title: string;
		onclose: () => void;
		children: Snippet;
		/** Stays at the foot: the panel's one main button. */
		footer?: Snippet;
		testid?: string;
		/** On a phone, where the panel is a full-screen sheet: a visible way back above the title ("Back to clients"). */
		backLabel?: string;
		/** Over the page instead of beside it (review 5.7): the page and the sidebar keep their
		 *  shape. For a panel of choices that does not need the page beside it (Sharing and QC). */
		overlay?: boolean;
	} = $props();

	const id = $props.id();
	const open = $derived(key !== null);
	// Decided when it opens and kept, so turning a tablet never rebuilds a half-filled form.
	let mode = $state<'beside' | 'sheet' | null>(null);
	let heading = $state<HTMLElement>();
	let returnTo: HTMLElement | null = null;

	$effect(() => {
		if (open && mode === null) {
			returnTo = document.activeElement as HTMLElement | null;
			mode = window.matchMedia('(min-width: 1024px)').matches ? 'beside' : 'sheet';
		} else if (!open && mode !== null) {
			mode = null;
			void tick().then(() => {
				if (document.activeElement === document.body || !document.activeElement) returnTo?.focus();
			});
		}
	});

	// Another row swaps the content: the new title gets the focus.
	$effect(() => {
		void key;
		if (mode === 'beside') heading?.focus({ preventScroll: true });
	});

	// Beside the page: the page narrows (`html[data-panel]`, the layout's `.content` rule) and the
	// sidebar folds under 1,440 px (`html[data-side-panel]`, R8; the Ask panel sets only the first).
	// A phone's sheet covers the bottom bar (`html[data-dialog-open]`).
	$effect(() => {
		if (mode === 'sheet') return markDialogOpen();
		if (mode !== 'beside' || overlay) return;
		const panel = markPanelOpen();
		const side = holdFlag('data-side-panel', 'open');
		return () => {
			panel();
			side();
		};
	});

	function escape(event: KeyboardEvent) {
		if (event.key !== 'Escape' || event.defaultPrevented || mode !== 'beside') return;
		// A menu, list, popover or dialog that is open takes the key for itself.
		if (document.querySelector('[data-state="open"]:is([role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"])')) return;
		if ((event.target as Element | null)?.closest?.('[data-inline-open]')) return;
		onclose();
	}
</script>

<svelte:window onkeydown={escape} />

{#snippet body()}
	{#if backLabel && mode === 'sheet'}
		<button type="button" class="btn text ui-side__back" onclick={onclose}><Icon path={CHEVRON_LEFT} size={18} />{backLabel}</button>
	{/if}
	<div class="ui-side__head">
		<h2 id="{id}-t" tabindex="-1" bind:this={heading}>{title}</h2>
		<button type="button" class="btn icon" aria-label="Close {title}" onclick={onclose}><Icon path={CLOSE} /></button>
	</div>
	<div class="ui-side__body">{@render children()}</div>
	{#if footer}<div class="ui-side__foot">{@render footer()}</div>{/if}
{/snippet}

{#if open && mode === 'beside'}
	<aside class="ui-side" class:overlay aria-labelledby="{id}-t" data-testid={testid}>{@render body()}</aside>
{:else if open && mode === 'sheet'}
	<Dialog.Root open onOpenChange={(o) => !o && onclose()}>
		<Dialog.Portal>
			<Dialog.Content
				class="ui-side sheet"
				aria-labelledby="{id}-t"
				data-testid={testid}
				interactOutsideBehavior="ignore"
				onOpenAutoFocus={(e) => {
					e.preventDefault();
					heading?.focus();
				}}
				onEscapeKeydown={(e) => {
					e.preventDefault();
					onclose();
				}}
				onCloseAutoFocus={(e) => {
					e.preventDefault();
					returnTo?.focus();
				}}
			>
				{@render body()}
			</Dialog.Content>
		</Dialog.Portal>
	</Dialog.Root>
{/if}

<style>
	/* Over the page (review 5.7): a shadow says it stands above it. */
	.overlay {
		box-shadow: -12px 0 32px rgb(0 0 0 / 0.45);
	}
	/* A phone's sheet: the way back is a word above the title, not only the X. */
	.ui-side__back {
		flex: none;
		align-self: flex-start;
		margin: var(--space-2) var(--space-3) 0;
	}
</style>
