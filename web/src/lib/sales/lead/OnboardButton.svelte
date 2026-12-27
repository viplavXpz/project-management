<script lang="ts">
	/**
	 * Mark onboarded: the company becomes a portal client and project (design §11). Shown plainly
	 * when someone at the company is at DC or MS, and always under "More". Afterwards it reads
	 * "Onboarded" and, for people who may open projects, links to the project.
	 */
	import { page } from '$app/state';
	import { api } from '$lib/api/client';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import OnboardDialog from './OnboardDialog.svelte';
	import { readyToOnboard, type OnboardCheck } from './onboard';

	let { companyId, onentry }: {
		companyId: string;
		/** The page's own "..." menu takes "Mark onboarded…" (told here) instead of a second "..." of this button's. */
		onentry?: (entry: { label: string; onselect: () => void } | null) => void;
	} = $props();

	let check = $state<OnboardCheck | null>(null);
	let open = $state(false);
	let projectId = $state<string | null>(null);

	const canOpenProject = $derived(!!page.data.me?.studio_caps?.includes('project.view'));

	$effect(() => {
		const id = companyId;
		check = null;
		void (async () => {
			try {
				const res = await api(fetch, `/api/sales/onboard/${id}/check`);
				if (res.ok && id === companyId) {
					check = (await res.json()) as OnboardCheck;
					projectId = check.project_id ?? null;
				}
			} catch {
				// No button this time; the page still works.
			}
		})();
	});

	// Only while the plain button is not shown (no one is at DC or MS yet).
	$effect(() => {
		const inMenu = !!check && !check.already_onboarded && !readyToOnboard(check.people);
		onentry?.(inMenu ? { label: 'Mark onboarded…', onselect: () => (open = true) } : null);
	});

	function done(project: string) {
		projectId = project;
		if (check) check = { ...check, already_onboarded: true, project_id: project };
	}
</script>

{#if check}
	{#if check.already_onboarded}
		<span class="onboarded" data-testid="onboarded">
			Onboarded{#if projectId && canOpenProject}{' · '}<a href={`/projects/${projectId}`}>Open project</a>{/if}
		</span>
	{:else if readyToOnboard(check.people)}
		<button type="button" class="btn" data-testid="onboard-button" onclick={() => (open = true)}>Mark onboarded</button>
	{:else if !onentry}
		<OverflowMenu label="More for this company" items={[{ label: 'Mark onboarded…', onselect: () => (open = true) }]} />
	{/if}
	<OnboardDialog bind:open {companyId} {check} ondone={done} />
{/if}

<style>
	.onboarded {
		color: var(--text-2);
	}
	.onboarded a {
		color: var(--text-strong);
	}
</style>
