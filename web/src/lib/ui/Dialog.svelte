<script lang="ts" module>
	/** Each open dialog's opener, by the dialog's id (`data-dialog-id`). */
	const openers = new Map<string, () => HTMLElement | null>();
</script>

<script lang="ts">
	/**
	 * Dialog: the one modal window of the app (Bits UI Dialog underneath).
	 *
	 * Use it for anything that must be answered or finished before the person goes on: a
	 * confirmation, a form that needs a decision, a short wizard step. For a small panel that
	 * hangs off a control and does not block the page, use `Popover`.
	 *
	 * Behaviour you get for free: focus is trapped inside while it is open (not while a
	 * walk-through is on screen, so its note can be reached; see lib/guides), Tab loops, Escape
	 * closes it, the page behind cannot be scrolled or clicked, it is announced as a modal
	 * `dialog` named by its title, and focus goes back to the control that was focused when it
	 * opened (even if it was opened from code, not from a trigger).
	 *
	 * ```svelte
	 * <Dialog bind:open title="Delete this plan?" description="This cannot be undone.">
	 *   <div class="ui-dialog__actions">
	 *     <button class="btn quiet" onclick={() => (open = false)}>Cancel</button>
	 *     <button class="btn danger" onclick={remove}>Delete</button>
	 *   </div>
	 * </Dialog>
	 * ```
	 *
	 * Clicking the dimmed page behind does NOT close it (a stray tap must not throw away a typed
	 * form); Escape does, unless `dismissible` is false. Give `dirty` to a dialog that holds typed
	 * work: Escape (and Back, which closes a dialog the way Escape does) then asks "Close without
	 * saving?" first, and a reload or a link away asks too (`unsaved.svelte.ts`).
	 */
	import { Dialog } from 'bits-ui';
	import type { Snippet } from 'svelte';
	import { guides } from '$lib/guides/run.svelte';
	import { markDialogOpen } from './dialog-flag';
	import { menuOpener } from './menu-opener';
	import { findSpot, spotOf, usable, type Spot } from './focus-return';
	import { edgesY } from './scroll-hint';
	import { askToClose, holdUnsaved } from './unsaved.svelte';

	let {
		open = $bindable(false),
		title,
		description,
		dismissible = true,
		size = 'md',
		class: className = '',
		initialFocus,
		returnFocus,
		onOpenChange,
		dirty,
		children
	}: {
		/** Whether it is open. Bind it: `bind:open`. */
		open?: boolean;
		/** The dialog's name (a real `<h2>`, and its accessible name). Required. */
		title: string;
		/** What the dialog is about: plain text, or a snippet for richer content. Read out as its description. */
		description?: string | Snippet;
		/** False while work is in flight: Escape does nothing. The caller closes it when it is safe. Default true. */
		dismissible?: boolean;
		/** Width: `sm` 28rem (a yes/no), `md` 32rem (a short form, default), `lg` 44rem. It never exceeds the screen. */
		size?: 'sm' | 'md' | 'lg';
		/** Extra class for the content box (for example a hook for tests). */
		class?: string;
		/** The control that gets focus on open. Default: the first focusable control. */
		initialFocus?: () => HTMLElement | null | undefined;
		/** Where focus goes on close when the control that had it is gone (a dialog opened from another dialog).
		 *  Without it, the same control drawn again, else the row that took its place (`focus-return.ts`). */
		returnFocus?: () => HTMLElement | null | undefined;
		/** Called when the person closes it (Escape). Not called when the caller sets `open` itself. */
		onOpenChange?: (open: boolean) => void;
		/** True while the dialog holds typed work that closing would lose: Escape and Back ask first. */
		dirty?: boolean;
		/** The body: text, a form, and a `.ui-dialog__actions` row of buttons. */
		children: Snippet;
	} = $props();

	// The focused control at the moment it opens: where focus returns on close. Captured before
	// the DOM updates (`$effect.pre`), because Bits moves focus into the dialog as it mounts.
	// A dialog opened by another one as that one closes (the consent asked after a change) finds
	// the focus still on the first one's button, which is gone by the time this one closes: then
	// the focus goes where the first one's would have gone (FIND-1).
	const uid = $props.id();
	let returnTo: HTMLElement | null = null;
	let chained: HTMLElement | null = null;
	// Opened by a menu item: the item is gone when this closes, so the focus goes to the menu's
	// button (menu-opener.ts; the phone's lead bar "…", sales crawl 22 Dec).
	let fromMenu: HTMLElement | null = null;
	// How to find the opener again when the page drew it anew while this was open (focus-return.ts;
	// UI audit 24 Dec, no. 30: Assign and "Why is it late?" left the focus on <body>).
	let spot: Spot | null = null;
	let menuSpot: Spot | null = null;
	$effect.pre(() => {
		if (!open || typeof document === 'undefined') return;
		returnTo = document.activeElement as HTMLElement | null;
		fromMenu = menuOpener(returnTo);
		spot = spotOf(returnTo);
		menuSpot = spotOf(fromMenu);
		const host = returnTo?.closest?.('[data-dialog-id]')?.getAttribute('data-dialog-id');
		chained = host && host !== uid ? (openers.get(host)?.() ?? null) : null;
	});
	$effect(() => {
		openers.set(uid, () => returnTo);
		return () => openers.delete(uid);
	});

	// `html[data-dialog-open]` while it is open (R8): the phone's bottom bar hides behind it. Cleared
	// as soon as it starts closing, so the control focus goes back to is drawn again by then.
	let release: (() => void) | null = null;
	$effect.pre(() => {
		if (open && !release) release = markDialogOpen();
		if (!open && release) {
			release();
			release = null;
		}
	});
	$effect(() => () => {
		release?.();
		release = null;
	});

	// Typed work (1.1): held as unsaved while open, and Escape asks before it is thrown away.
	$effect(() => {
		if (!open) return;
		return holdUnsaved(() => open && !!dirty);
	});
	let asking = false;
	function escapeKeydown(event: KeyboardEvent) {
		if (!dirty) return;
		event.preventDefault();
		if (asking) return;
		asking = true;
		void askToClose()
			.then((ok) => {
				if (!ok) return;
				open = false;
				onOpenChange?.(false);
			})
			.finally(() => (asking = false));
	}

	// More below the buttons' row (UI audit 23 Dec, no. 91): `data-more-below` on the box while it
	// is scrolled short of its end, so the sticky row draws a line and the content a fade above it
	// (ui-kit.css). A field under the row is then never taken for missing.
	let box = $state<HTMLElement | null>(null);
	$effect(() => {
		const el = box;
		if (!el) return;
		const mark = () => el.toggleAttribute('data-more-below', edgesY(el).bottom);
		mark();
		el.addEventListener('scroll', mark, { passive: true });
		const sizes = new ResizeObserver(mark);
		sizes.observe(el);
		for (const child of el.children) sizes.observe(child);
		const changes = new MutationObserver(mark);
		changes.observe(el, { subtree: true, childList: true });
		return () => {
			el.removeEventListener('scroll', mark);
			sizes.disconnect();
			changes.disconnect();
		};
	});

	function openAutoFocus(event: Event) {
		const target = initialFocus?.();
		if (target) {
			event.preventDefault();
			target.focus();
		}
	}

	function closeAutoFocus(event: Event) {
		const kept = returnTo && returnTo !== document.body && returnTo.isConnected ? returnTo : null;
		// Still in the page but not drawn (drawn again elsewhere): look for it, and use it only
		// when nothing better is found.
		const back = kept && usable(kept) ? kept : null;
		const target =
			back ??
			(chained?.isConnected
				? chained
				: fromMenu?.isConnected
					? fromMenu
					: (returnFocus?.() ?? findSpot(menuSpot ?? spot, box) ?? kept));
		if (target) {
			event.preventDefault();
			target.focus();
		}
		returnTo = null;
		chained = null;
		fromMenu = null;
		spot = null;
		menuSpot = null;
	}
</script>

<Dialog.Root bind:open {onOpenChange}>
	<Dialog.Portal>
		<Dialog.Overlay class="ui-overlay {className}" />
		<Dialog.Content
			bind:ref={box}
			data-dialog-id={uid}
			class="ui-dialog {size} {className}"
			escapeKeydownBehavior={dismissible ? 'close' : 'ignore'}
			onEscapeKeydown={escapeKeydown}
			interactOutsideBehavior="ignore"
			trapFocus={!guides.active}
			onOpenAutoFocus={openAutoFocus}
			onCloseAutoFocus={closeAutoFocus}
		>
			<Dialog.Title>
				{#snippet child({ props })}
					<h2 {...props} class="ui-dialog__title">{title}</h2>
				{/snippet}
			</Dialog.Title>
			{#if description}
				<Dialog.Description>
					{#snippet child({ props })}
						{#if typeof description === 'string'}
							<p {...props} class="muted">{description}</p>
						{:else}
							<div {...props}>{@render description()}</div>
						{/if}
					{/snippet}
				</Dialog.Description>
			{/if}
			{@render children()}
		</Dialog.Content>
	</Dialog.Portal>
</Dialog.Root>
