<script lang="ts">
	/**
	 * Menu: a button that opens a list of actions (Bits UI Dropdown Menu underneath). For "More
	 * actions" on a row or card, and for any place that would otherwise have three small buttons.
	 *
	 * Not for choosing a value (use `Select`) and not for navigation between pages (use links).
	 * Arrow keys move, Enter/Space chooses, Escape closes and returns focus to the button, and
	 * typing a letter jumps to the item.
	 *
	 * ```svelte
	 * <Menu label="Actions for Final 2" items={[
	 *   { label: 'Rename', onselect: rename },
	 *   { type: 'separator' },
	 *   { label: 'Take back', onselect: withdraw, danger: true }
	 * ]} />
	 * ```
	 *
	 * The button shows `triggerText` (default "Actions"); `label` is its accessible name when the
	 * visible text is not enough ("Actions for Final 2"). Pass a `trigger` snippet to draw the
	 * button yourself (you must spread `props` onto a `<button>`).
	 */
	import { DropdownMenu } from 'bits-ui';
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import { CHEVRON_DOWN } from './icons';
	import { noteMenuChoice } from './menu-opener';
	import type { MenuEntry } from './types';

	let {
		items,
		label,
		triggerText = 'Actions',
		open = $bindable(false),
		align = 'start',
		side = 'bottom',
		sideOffset = 4,
		disabled = false,
		trigger
	}: {
		items: MenuEntry[];
		/** The button's accessible name, if it should say more than its text. */
		label?: string;
		/** The text on the default button. */
		triggerText?: string;
		open?: boolean;
		/** Which edge of the button the list lines up with. */
		align?: 'start' | 'center' | 'end';
		/** Which side of the button the list opens on (the sidebar's menus open to its right). */
		side?: 'top' | 'right' | 'bottom' | 'left';
		/** The gap between the button and the list, in px (the sidebar's menus clear its edge). */
		sideOffset?: number;
		disabled?: boolean;
		/** Draws the button yourself: spread `props` onto a `<button>`. */
		trigger?: Snippet<[{ props: Record<string, unknown> }]>;
	} = $props();

	let button = $state<HTMLElement | null>(null);

	// Escape (or a choice) gives the focus back to the button. Bits UI does that only for a button
	// in the Tab order; a table heading's menu button is reached by the arrow keys (tabindex -1),
	// and its focus fell to <body> (sales crawl, 22 Dec). So it is done here for those.
	function closeAutoFocus(event: Event) {
		if (event.defaultPrevented || !button?.isConnected || button.tabIndex >= 0) return;
		event.preventDefault();
		button.focus();
	}

	// A dialog an item opens gives the focus back to this button when it closes (menu-opener.ts).
	function choose(onselect: (() => void) | undefined) {
		noteMenuChoice(button);
		onselect?.();
	}
</script>

<DropdownMenu.Root bind:open>
	{#if trigger}
		<DropdownMenu.Trigger {disabled} bind:ref={button}>
			{#snippet child({ props })}
				{@render trigger({ props: { ...props, 'aria-label': label } })}
			{/snippet}
		</DropdownMenu.Trigger>
	{:else}
		<DropdownMenu.Trigger {disabled} class="btn quiet" aria-label={label} bind:ref={button}>
			{triggerText}
			<Icon path={CHEVRON_DOWN} size={18} />
		</DropdownMenu.Trigger>
	{/if}
	<DropdownMenu.Portal>
		<DropdownMenu.Content class="ui-panel ui-menu" {sideOffset} {side} {align} collisionPadding={8} onCloseAutoFocus={closeAutoFocus}>
			{#each items as entry, i (i)}
				{#if entry.type === 'separator'}
					<DropdownMenu.Separator class="ui-sep" />
				{:else if entry.type === 'label'}
					<p class="ui-menu__label">{entry.label}</p>
				{:else if entry.href}
					<DropdownMenu.Item class="ui-item {entry.danger ? 'danger' : ''}" disabled={entry.disabled} onSelect={() => choose(entry.onselect)}>
						{#snippet child({ props })}
							<a {...props} href={entry.href}>{entry.label}</a>
						{/snippet}
					</DropdownMenu.Item>
				{:else}
					<DropdownMenu.Item class="ui-item {entry.danger ? 'danger' : ''}" disabled={entry.disabled} onSelect={() => choose(entry.onselect)}>
						{entry.label}
					</DropdownMenu.Item>
				{/if}
			{/each}
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>
