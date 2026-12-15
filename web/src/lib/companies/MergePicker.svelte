<script lang="ts">
	/** "Merge with another company…": search by name, choose the other company; the merge dialog follows. */
	import { api } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { stageText, type CompanyItem } from './company';

	let { open = $bindable(false), company, onpick }: {
		open?: boolean;
		/** The company the page shows: it is left out of the results. */
		company: { id: string; name: string };
		onpick: (other: CompanyItem) => void;
	} = $props();

	let q = $state('');
	let found = $state<CompanyItem[]>([]);
	let failed = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let asked = 0;

	async function search(text: string) {
		const mine = ++asked;
		try {
			const res = await api(fetch, `/api/companies?${new URLSearchParams({ q: text, limit: '10' })}`);
			if (!res.ok) throw new Error(String(res.status));
			const page = (await res.json()) as { items: CompanyItem[] };
			if (mine === asked) {
				found = page.items.filter((c) => c.id !== company.id);
				failed = false;
			}
		} catch {
			if (mine === asked) failed = true;
		}
	}

	$effect(() => {
		if (!open) return;
		q = company.name;
		void search(company.name);
	});

	function typing() {
		clearTimeout(timer);
		timer = setTimeout(() => void search(q.trim()), 250);
	}
</script>

<Dialog bind:open title="Merge {company.name} with another company" size="sm">
	<div class="picker">
		<label>
			<span class="label">Find the other company</span>
			<input class="input" type="search" bind:value={q} oninput={typing} autocomplete="off" maxlength="100" data-testid="merge-search" />
		</label>
		<FormMessage message={failed ? 'The companies could not be loaded. Try again.' : ''} />
		{#if found.length === 0 && !failed}
			<EmptyState line="No other company matches." />
		{:else}
			<ul class="results">
				{#each found as c (c.id)}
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
