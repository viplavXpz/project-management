<script lang="ts">
	/**
	 * PickList: a button that opens a short list of people (or things) to tick. With `multiple` the
	 * list stays open while ticking and `onpick` runs once, when it closes; without it, one press
	 * chooses and closes. It never saves by itself: the caller does (`InlineEdit`, a plan's row).
	 *
	 * ```svelte
	 * <PickList multiple look="field" label="People on Modelling" text="Meera" values={['u1']} options={people} onpick={save} />
	 * ```
	 */
	import { Popover } from 'bits-ui';
	import Icon from './Icon.svelte';
	import { CHECK, CHEVRON_DOWN } from './icons';
	import type { Option } from './types';

	let {
		label,
		name,
		text = '',
		placeholder = 'Nobody',
		values,
		options,
		multiple = false,
		look = 'inline',
		disabled = false,
		invalid = false,
		describedBy,
		trigger = $bindable(null),
		onpick
	}: {
		/** What is chosen here ("People on Modelling"); also the list's name. */
		label: string;
		/** The button's whole name, when "Meera, change People on Modelling" does not fit it. */
		name?: string;
		/** The chosen ones in words. */
		text?: string;
		placeholder?: string;
		values: string[];
		options: Option[];
		multiple?: boolean;
		/** `inline`: text with a dotted line on hover. `field`: looks like a field. `button`: a small quiet button. */
		look?: 'inline' | 'field' | 'button';
		disabled?: boolean;
		invalid?: boolean;
		describedBy?: string;
		trigger?: HTMLElement | null;
		/** Multiple: the new set, when the list closes. Single: the one pressed. */
		onpick: (values: string[]) => void;
	} = $props();

	let open = $state(false);
	let picked = $state<string[]>([]);

	function changed(o: boolean) {
		if (o) picked = values.filter(Boolean);
		else if (multiple) onpick($state.snapshot(picked));
	}
	function pick(v: string) {
		if (multiple) {
			picked = picked.includes(v) ? picked.filter((x) => x !== v) : [...picked, v];
			return;
		}
		open = false;
		onpick([v]);
	}
	function listKey(event: KeyboardEvent) {
		const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
		if (!step) return;
		event.preventDefault();
		const all = [...(event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('button')];
		const at = all.indexOf(document.activeElement as HTMLElement);
		all[(at + step + all.length) % all.length]?.focus();
	}
</script>

<Popover.Root bind:open onOpenChange={changed}>
	<Popover.Trigger
		class={look === 'field' ? 'ui-field' : look === 'button' ? 'btn quiet small' : `ui-inline ${text ? '' : 'none'}`}
		{disabled}
		aria-label={name ?? `${text || placeholder}, change ${label}`}
		aria-invalid={invalid ? 'true' : undefined}
		aria-describedby={describedBy}
		title={look === 'field' && text ? text : undefined}
		bind:ref={trigger}
	>
		<span class={look === 'field' ? `ui-value ${text ? '' : 'ui-placeholder'}` : undefined}>{text || placeholder}</span>
		{#if look === 'field'}<span class="ui-chevron"><Icon path={CHEVRON_DOWN} /></span>{/if}
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content class="ui-panel ui-list" role="dialog" aria-label={label} sideOffset={4} align="start" collisionPadding={8}>
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div onkeydown={listKey}>
				{#each options as o (o.value)}
					<button type="button" class="ui-item pick" aria-pressed={picked.includes(o.value)} disabled={o.disabled} onclick={() => pick(o.value)}>
						<span>{o.label}{#if o.hint}<span class="ui-item__hint">{o.hint}</span>{/if}</span>
						{#if picked.includes(o.value)}<span class="ui-item__check"><Icon path={CHECK} size={18} /></span>{/if}
					</button>
				{/each}
			</div>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	.pick {
		width: 100%;
		border: 0;
		background: none;
		font: inherit;
		text-align: start;
	}
	.pick:hover,
	.pick:focus-visible {
		background: var(--surface-3);
	}
</style>
