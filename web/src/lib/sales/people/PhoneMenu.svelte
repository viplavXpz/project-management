<script lang="ts">
	/**
	 * The menu on every phone number (design §7.2): Call (or "Call from my phone"), WhatsApp on the
	 * main number, Copy number. A disabled item says why. Owner: lane A. Fixed props (contract C6).
	 */
	import Menu from '$lib/ui/Menu.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import type { PersonRef, PhoneRef } from '../types';
	import { phoneMenuItems } from './phone-menu';

	let { person, phone, more = [] }: {
		person: PersonRef;
		phone: PhoneRef;
		/** Entries after a line: editing the number, on the person page. */
		more?: MenuEntry[];
	} = $props();

	const entries = $derived<MenuEntry[]>([
		...phoneMenuItems(person, phone).map((i) => ({
			label: i.reason && i.disabled ? `${i.label} (${i.reason})` : i.label,
			disabled: i.disabled,
			onselect: i.run
		})),
		...(more.length ? [{ type: 'separator' as const }, ...more] : [])
	]);
</script>

<span class="number" class:bad={!phone.valid}>
	<Menu items={entries} label="Options for {phone.e164}">
		{#snippet trigger({ props })}
			<button {...props} type="button" class="num-btn" data-testid="phone-menu">
				{phone.e164}<span class="caret" aria-hidden="true"> ▾</span>
			</button>
		{/snippet}
	</Menu>
	{#if phone.is_main}<span class="main">main</span>{/if}
</span>

<style>
	.number {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
	.num-btn {
		min-height: var(--hit);
		padding: 0 var(--space-1);
		border: 0;
		background: none;
		color: var(--text-strong);
		font: inherit;
		cursor: pointer;
		font-variant-numeric: tabular-nums;
	}
	.num-btn:hover {
		text-decoration: underline;
	}
	.bad .num-btn {
		color: var(--text-2);
		text-decoration: line-through;
	}
	.main {
		font: var(--t-tiny);
		color: var(--text-2);
	}
</style>
