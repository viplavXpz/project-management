<!--
	Pick one person from a short list, in two groups ("Suggested", "Everyone else"), each with the
	words that help to choose (free this week, busy 3 of 5 days). A search box shows from 9 people
	up. It only chooses: the dialog around it writes. Its people and words come in as props, so the
	choice of a second pair of eyes can use the same list with its own words (`for=qc`).
-->
<script lang="ts">
	import { emptyWords, groupPeople, showSearch, type PickPerson } from './pass-on-rules';

	let {
		people,
		value = $bindable(''),
		firstLabel = 'Suggested',
		restLabel = 'Everyone else',
		searchLabel = 'Search people',
		emptyText = '',
		id
	}: {
		people: PickPerson[];
		/** The chosen person's id, '' for none. */
		value?: string;
		firstLabel?: string;
		restLabel?: string;
		searchLabel?: string;
		/** Said when there is nobody to choose at all. */
		emptyText?: string;
		/** Prefix for the ids of its own parts. */
		id: string;
	} = $props();

	let query = $state('');
	const groups = $derived(groupPeople(people, query));
	const none = $derived(groups.first.length + groups.rest.length === 0);
</script>

<div class="picker" data-testid="person-picker">
	{#if showSearch(people.length)}
		<label for="{id}-search" class="lab">{searchLabel}</label>
		<input id="{id}-search" class="input" type="search" bind:value={query} autocomplete="off" />
	{/if}
	{@render section('first', firstLabel, groups.first)}
	{@render section('rest', restLabel, groups.rest)}
	{#if none}<p class="empty" role="status">{emptyWords(people.length, emptyText)}</p>{/if}
</div>

{#snippet section(key: string, label: string, list: PickPerson[])}
	{#if list.length > 0}
		<div role="group" aria-labelledby="{id}-{key}">
			<p class="grp" id="{id}-{key}">{label}</p>
			{#each list as p (p.id)}
				<button type="button" class="pick" aria-pressed={value === p.id} data-person={p.id} onclick={() => (value = p.id)}>
					<span class="name">{p.name}</span>
					<span class="detail">{p.detail}</span>
				</button>
			{/each}
		</div>
	{/if}
{/snippet}

<style>
	.picker {
		display: grid;
		gap: var(--space-2);
	}
	.lab,
	.grp,
	.empty {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.grp {
		margin-top: var(--space-3);
	}
	.pick {
		display: flex;
		width: 100%;
		min-height: 52px;
		align-items: center;
		gap: var(--space-3);
		border: 0;
		border-bottom: 1px solid var(--border);
		background: none;
		color: var(--text);
		text-align: left;
		padding: var(--space-2);
		cursor: pointer;
	}
	.pick:hover {
		background: var(--surface-2);
	}
	.pick[aria-pressed='true'] {
		background: var(--surface-3);
		box-shadow: inset 2px 0 var(--text-strong);
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.detail {
		margin-left: auto;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
		text-align: right;
	}
	/* On a phone the role stands under the name: beside it the name broke ("Ravi / Kumar") and the
	   role wrapped into ragged right-aligned lines (UI audit 23 Dec, 69). */
	@media (max-width: 767px) {
		.pick {
			flex-direction: column;
			align-items: flex-start;
			justify-content: center;
			gap: 0;
		}
		.detail {
			margin-left: 0;
			text-align: left;
		}
	}
</style>
