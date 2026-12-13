<script lang="ts">
	/**
	 * A day picker in a cell: it opens at once; choosing a day saves it and leaves the cell
	 * selected, Escape closes the calendar and a second Escape cancels. With `clearable` the day can
	 * be taken away. A time (Follow-up) comes from the column's own editor.
	 */
	import { onMount } from 'svelte';
	import DatePicker from '../../DatePicker.svelte';

	let { value, label, clearable = true, onsave, oncancel }: {
		/** `YYYY-MM-DD` or ''. */
		value: string;
		label: string;
		clearable?: boolean;
		onsave: (value: string | null, move: 'stay') => void;
		oncancel: () => void;
	} = $props();

	let day = $state((() => value)());
	let host = $state<HTMLElement>();
	const original = (() => value)();

	onMount(() => {
		// Open the calendar as the editor appears: one key press, not two.
		host?.querySelector('button')?.click();
	});

	function changed(v: string) {
		if (v === original) return oncancel();
		onsave(v === '' ? null : v, 'stay');
	}
</script>

<svelte:window
	onpointerdown={(e) => {
		const t = e.target as Element | null;
		if (t && !host?.contains(t) && !t.closest('.ui-popover, .ui-cal')) oncancel();
	}}
/>
<div bind:this={host} class="date">
	<DatePicker bind:value={day} {label} {clearable} onValueChange={changed} />
</div>

<style>
	.date {
		width: 100%;
	}
</style>
