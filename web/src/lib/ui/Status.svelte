<script lang="ts">
	/**
	 * Status: a small pill, 22 px tall: the kind's colour at 14% behind a shape and a word (red late,
	 * amber at risk, blue with client or in progress, green done, grey not started or `neutral`).
	 * `neutral` has no shape and no default word: give it `text` ("Built-in"). Never show `at_risk`
	 * to a client.
	 *
	 * ```svelte
	 * <Status kind="late" text="3 days late" />
	 * <Status kind={task.status} label="Status of Modelling" options={['not_started', 'in_progress', 'done']}
	 *   onchange={(kind) => save(kind)} />
	 * ```
	 *
	 * With `options` and `onchange` it is a list to choose from, named by `label`.
	 */
	import { Select } from 'bits-ui';
	import Icon from './Icon.svelte';
	import { CHECK, CHEVRON_DOWN, STATUS_SHAPE, STATUS_TEXT, statusTone, type StatusKind } from './icons';

	let { kind, text, label, options, disabled = false, onchange, testid }: {
		kind: StatusKind;
		/** The word(s); default "Not started", "In progress", "With client", "Done", "At risk", "Late". */
		text?: string;
		/** Names the list when it can be changed: "Status of Modelling". */
		label?: string;
		/** The states to choose from. Without them the status is plain text. */
		options?: StatusKind[];
		disabled?: boolean;
		onchange?: (kind: StatusKind) => void;
		testid?: string;
	} = $props();

	const word = $derived(text ?? STATUS_TEXT[kind]);
	const tone = $derived(statusTone(kind));
</script>

{#snippet shape(k: StatusKind)}
	{#if k !== 'neutral'}<svg class="shape" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
		{#if STATUS_SHAPE[k].fill}<path d={STATUS_SHAPE[k].fill} fill="currentColor" />{/if}
		{#if STATUS_SHAPE[k].line}
			<path d={STATUS_SHAPE[k].line} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
		{/if}
	</svg>{/if}
{/snippet}

{#if options && onchange}
	<Select.Root
		type="single"
		value={kind}
		{disabled}
		items={options.map((o) => ({ value: o, label: STATUS_TEXT[o] }))}
		onValueChange={(v) => {
			if (v && v !== kind) onchange(v as StatusKind);
		}}
	>
		<Select.Trigger class="ui-pill {tone}" aria-label="{label ?? 'Status'}, {word}" data-testid={testid}>
			{@render shape(kind)}<span>{word}</span><Icon path={CHEVRON_DOWN} size={16} />
		</Select.Trigger>
		<Select.Portal>
			<Select.Content class="ui-panel ui-list" sideOffset={4} collisionPadding={8}>
				<Select.Viewport>
					{#each options as o (o)}
						<Select.Item value={o} label={STATUS_TEXT[o]} class="ui-item">
							{#snippet children({ selected })}
								<span class="ui-status-option {statusTone(o)}">{@render shape(o)}{STATUS_TEXT[o]}</span>
								{#if selected}<span class="ui-item__check"><Icon path={CHECK} size={18} /></span>{/if}
							{/snippet}
						</Select.Item>
					{/each}
				</Select.Viewport>
			</Select.Content>
		</Select.Portal>
	</Select.Root>
{:else}
	<span class="ui-pill {tone}" data-testid={testid} title={word}>{@render shape(kind)}<span>{word}</span></span>
{/if}
