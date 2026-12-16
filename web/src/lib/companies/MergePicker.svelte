<script lang="ts">
	/** "Merge with another company…": search by name, choose the other company; the merge dialog follows. */
	import { api } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { stageText, type CompanyItem } from './company';
	import { cleanName, likelyMatches } from './merge';

	let { open = $bindable(false), company, onpick }: {
		open?: boolean;
		/** The company the page shows: it is left out of the results. */
		company: { id: string; name: string };
		onpick: (other: CompanyItem) => void;
	} = $props();

	let q = $state('');
	let found = $state<CompanyItem[]>([]);
	/** Likely matches, shown while the search box is empty. */
	let suggested = $state<CompanyItem[]>([]);
	let failed = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let asked = 0;

	async function search(text: string, likely = false) {
		const mine = ++asked;
		try {
			// Empty box: look up the company's cleaned name only to find companies that look like it.
			const res = await api(fetch, `/api/companies?${new URLSearchParams({ q: likely ? cleanName(company.name) || company.name : text, limit: '10' })}`);
			if (!res.ok) throw new Error(String(res.status));
			const page = (await res.json()) as { items: CompanyItem[] };
			if (mine === asked) {
				if (likely) suggested = likelyMatches(company, page.items);
				else found = page.items.filter((c) => c.id !== company.id);
				failed = false;
			}
		} catch {
			if (mine === asked) failed = true;
		}
	}

	$effect(() => {
		if (!open) return;
		q = '';
		found = [];
		suggested = [];
		void search('', true);
	});

	function typing() {
		clearTimeout(timer);
		if (!q.trim()) {
			asked++;
			found = [];
			return;
		}
		timer = setTimeout(() => void search(q.trim()), 250);
	}

	const typed = $derived(q.trim() !== '');
	const shown = $derived(typed ? found : suggested);
</script>

<Dialog bind:open title="Merge {company.name} with another company" size="sm">
	<div class="picker">
		<label>
			<span class="label">Search for the other company</span>
			<input class="input" type="search" bind:value={q} oninput={typing} autocomplete="off" maxlength="100" data-testid="merge-search" />
		</label>
		<FormMessage message={failed ? 'The companies could not be loaded. Try again.' : ''} />
		{#if !typed && suggested.length > 0}<p class="label" data-testid="merge-likely">Looks like {company.name}</p>{/if}
		{#if shown.length === 0 && !failed}
			<EmptyState line={typed ? 'No other company matches.' : 'No likely matches. Search by name.'} />
		{:else}
			<ul class="results">
				{#each shown as c (c.id)}
					<li>
						<button type="button" class="btn quiet" onclick={() => ((open = false), onpick(c))} data-testid="merge-pick">
							<span>{c.name}</span> <span class="muted">{stageText(c)}</span>
						</button>
					</li>
				{/each}
			</ul>
		{/if}
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		</div>
	</div>
</Dialog>

<style>
	.picker {
		display: grid;
		gap: var(--space-3);
	}
	.label {
		display: block;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	input {
		width: 100%;
	}
	.results {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
	}
	.results .btn {
		width: 100%;
		justify-content: space-between;
	}
	.muted {
		color: var(--text-2);
	}
</style>
