<script lang="ts">
	/**
	 * Popover: a small non-modal panel that hangs off a control or off a point on the screen
	 * (Bits UI Popover underneath). For a short form or extra detail next to what it is about:
	 * a comment box on a video frame, a pin on a 3D model, "More info" beside a field.
	 *
	 * Unlike `Dialog` it does not block the page: clicking elsewhere or pressing Escape closes it.
	 * Focus moves into it when it opens and returns to where it was when it closes. It has the
	 * role `dialog` and is named by `label` (required). A search box marked `data-search` takes
	 * the focus on opening, and Escape empties it before a second Escape closes the panel.
	 *
	 * Anchor it ONE of three ways:
	 *  - `trigger`: a snippet that draws the button; spread `props` onto it.
	 *  - `anchor` as an element: it hangs off that element.
	 *  - `anchor` as `{ x, y }`: a point in viewport (client) pixels, for pins that are not DOM
	 *    controls. Update `anchor` when the pin moves; the panel follows it.
	 *
	 * ```svelte
	 * <Popover bind:open label="Comment at 00:12" anchor={{ x: pin.clientX, y: pin.clientY }}>
	 *   <textarea aria-label="Comment"></textarea>
	 * </Popover>
	 * ```
	 */
	import { Popover } from 'bits-ui';
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import { CLOSE } from './icons';
	import { loopTab } from './keyboard';
	import { menuOpener } from './menu-opener';

	let {
		open = $bindable(false),
		label,
		anchor,
		trigger,
		side = 'bottom',
		sideOffset = 8,
		align = 'center',
		closable = true,
		titled = false,
		keepOpenWithin,
		class: className = '',
		onOpenChange,
		children
	}: {
		open?: boolean;
		/** The panel's accessible name. Required. */
		label: string;
		/** An element, or a point in viewport pixels. Not needed when `trigger` is given. */
		anchor?: HTMLElement | { x: number; y: number } | null;
		/** Draws the button that opens it. Spread `props` onto a `<button>`. */
		trigger?: Snippet<[{ props: Record<string, unknown> }]>;
		side?: 'top' | 'right' | 'bottom' | 'left';
		/** The gap between the control and the panel, in px (the sidebar's panels clear its edge). */
		sideOffset?: number;
		align?: 'start' | 'center' | 'end';
		/** Show a Close button (44px, top right). Keep it on: phones have no Escape key. Default true. */
		closable?: boolean;
		/** Show `label` as the panel's visible title in its top bar, beside Close (panels that hold
		 *  a task of their own: a table's Filters, Columns, Views). Default false. */
		titled?: boolean;
		/**
		 * A CSS selector: a click or focus inside a matching element does NOT close the panel and
		 * focus is not held inside it, so the page can be used beside a half-written form (the
		 * video's keys and scrubber while a comment's in-out range is set). Tab still goes round
		 * inside the panel (review 13.4). Everything else keeps the usual behaviour.
		 */
		keepOpenWithin?: string;
		/** Extra class for the panel. */
		class?: string;
		onOpenChange?: (open: boolean) => void;
		children: Snippet;
	} = $props();

	const customAnchor = $derived.by(() => {
		if (!anchor) return null;
		if (anchor instanceof HTMLElement) return anchor;
		const { x, y } = anchor;
		return { getBoundingClientRect: () => DOMRect.fromRect({ x, y, width: 0, height: 0 }) };
	});

	// Where focus was when it opened, for return on close (needed when there is no trigger).
	let returnTo: HTMLElement | null = null;
	// Opened by a menu item ("Filter by this column"): the item is gone when this closes, so the
	// focus goes to the menu's button (menu-opener.ts; sales crawl, 22 Dec).
	let fromMenu: HTMLElement | null = null;
	$effect.pre(() => {
		if (open && typeof document !== 'undefined') {
			returnTo = document.activeElement as HTMLElement | null;
			fromMenu = menuOpener(returnTo);
		}
	});
	let panel = $state<HTMLElement | null>(null);
	const searchBox = () => panel?.querySelector<HTMLInputElement>('input[data-search]');
	function openAutoFocus(event: Event) {
		const box = searchBox();
		if (!box) return;
		event.preventDefault();
		box.focus();
	}
	function escapeKey(event: KeyboardEvent) {
		const box = searchBox();
		if (!box?.value) return;
		event.preventDefault();
		box.value = '';
		box.dispatchEvent(new Event('input', { bubbles: true }));
		box.focus();
	}
	function keepOpen(event: Event) {
		const target = event.target;
		if (keepOpenWithin && target instanceof Element && target.closest(keepOpenWithin)) event.preventDefault();
	}
	function closeAutoFocus(event: Event) {
		const gone = !returnTo || returnTo === document.body || !returnTo.isConnected;
		if (gone && fromMenu?.isConnected) {
			event.preventDefault();
			fromMenu.focus();
		} else if (!trigger && returnTo?.isConnected) {
			event.preventDefault();
			returnTo.focus();
		}
		returnTo = null;
		fromMenu = null;
	}
</script>

<Popover.Root bind:open {onOpenChange}>
	{#if trigger}
		<Popover.Trigger>
			{#snippet child({ props })}
				{@render trigger({ props })}
			{/snippet}
		</Popover.Trigger>
	{/if}
	<Popover.Portal>
		<Popover.Content
			bind:ref={panel}
			onOpenAutoFocus={openAutoFocus}
			onEscapeKeydown={escapeKey}
			class="ui-panel ui-popover {className}"
			role="dialog"
			aria-label={label}
			{side}
			{align}
			{sideOffset}
			collisionPadding={8}
			{customAnchor}
			trapFocus={!keepOpenWithin}
			onkeydown={keepOpenWithin ? (e: KeyboardEvent) => loopTab(e, e.currentTarget as HTMLElement) : undefined}
			onInteractOutside={keepOpen}
			onFocusOutside={keepOpen}
			onCloseAutoFocus={closeAutoFocus}
		>
			{#if closable || titled}
				<div class="ui-popover__bar" class:titled>
					{#if titled}<p class="ui-popover__title" aria-hidden="true">{label}</p>{/if}
					{#if closable}
						<Popover.Close class="btn icon ui-popover__close" aria-label="Close">
							<Icon path={CLOSE} size={18} />
						</Popover.Close>
					{/if}
				</div>
			{/if}
			{@render children()}
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>
