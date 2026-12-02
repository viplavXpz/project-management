<script lang="ts">
	/**
	 * OverflowMenu: the "..." of a row, a page or a bar. For rare things only: nothing a person
	 * needs daily, and never the only way to the main task. At most 7 items. Dangerous items go
	 * last, after a line, whatever order you pass them in.
	 *
	 * ```svelte
	 * <OverflowMenu label="More for Modelling" items={[
	 *   { label: 'Move up', onselect: up },
	 *   { label: 'Remove', danger: true, onselect: remove }
	 * ]} />
	 * ```
	 */
	import Icon from './Icon.svelte';
	import Menu from './Menu.svelte';
	import { MORE } from './icons';
	import { dangerLast } from './menu-order';
	import type { MenuEntry } from './types';

	let { label, items, testid }: {
		/** The button's name: "More for {what}". */
		label: string;
		items: MenuEntry[];
		testid?: string;
	} = $props();
</script>

<Menu {label} items={dangerLast(items)} align="end">
	{#snippet trigger({ props })}
		<button {...props} type="button" class="btn icon" data-testid={testid}><Icon path={MORE} /></button>
	{/snippet}
</Menu>
