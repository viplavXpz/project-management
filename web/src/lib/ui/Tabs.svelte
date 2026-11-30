<script lang="ts">
	/**
	 * Tabs: switch between sibling panels of one screen without leaving it (Bits UI Tabs).
	 * Left/Right arrows move between tabs, Home/End jump, Tab moves into the panel.
	 *
	 * Use it for views of the SAME thing (Overview / Files / History). Use links, not tabs, when
	 * each view is its own page with its own address. On a phone the tab row scrolls sideways.
	 *
	 * ```svelte
	 * <Tabs bind:value label="Project sections" tabs={[{ value: 'a', label: 'Overview' }, …]}>
	 *   {#snippet panel(tab)}
	 *     {#if tab === 'a'}…{:else}…{/if}
	 *   {/snippet}
	 * </Tabs>
	 * ```
	 *
	 * Only the open panel's content is rendered.
	 */
	import { Tabs } from 'bits-ui';
	import type { Snippet } from 'svelte';
	import type { TabItem } from './types';

	let {
		value = $bindable(),
		tabs,
		label,
		panel,
		onValueChange
	}: {
		/** The open tab's value. Bind it. Defaults to the first tab. */
		value?: string;
		tabs: TabItem[];
		/** Names the tab row ("Project sections"). Required. */
		label: string;
		/** Draws one panel, given the tab's value. */
		panel: Snippet<[string]>;
		onValueChange?: (value: string) => void;
	} = $props();

	$effect.pre(() => {
		if (value === undefined && tabs.length) value = (tabs.find((t) => !t.disabled) ?? tabs[0]).value;
	});
</script>

<Tabs.Root bind:value={() => value ?? '', (v) => (value = v)} {onValueChange}>
	<Tabs.List class="ui-tabs__list" aria-label={label}>
		{#each tabs as tab (tab.value)}
			<Tabs.Trigger value={tab.value} disabled={tab.disabled} class="ui-tabs__tab">{tab.label}</Tabs.Trigger>
		{/each}
	</Tabs.List>
	{#each tabs as tab (tab.value)}
		<Tabs.Content value={tab.value} class="ui-tabs__panel">
			{#if value === tab.value}{@render panel(tab.value)}{/if}
		</Tabs.Content>
	{/each}
</Tabs.Root>
