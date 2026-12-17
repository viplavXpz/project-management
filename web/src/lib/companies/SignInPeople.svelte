<script lang="ts">
	/**
	 * "Who can sign in": the client people of this company's projects, read from each project when
	 * the section is drawn (the same list as the project's People tab). Names and status words.
	 */
	import { api } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { SIGN_IN_STATUS, type CompanyProject } from './company';

	type Person = components['schemas']['ProjectPersonStudio'];

	let { projects }: { projects: CompanyProject[] } = $props();

	interface Seen {
		id: string;
		project: string;
		people: Person[] | null;
	}
	let rows = $state<Seen[]>([]);
	let loaded = $state(false);

	$effect(() => {
		const mine = projects.filter((p): p is CompanyProject & { id: string } => !!p.id);
		const ids = mine.map((p) => p.id).join();
		rows = mine.map((p) => ({ id: p.id, project: p.name, people: null }));
		loaded = false;
		void Promise.all(
			mine.map(async (p, i) => {
				try {
					const res = await api(fetch, `/api/projects/${p.id}/people`);
					const body = res.ok ? ((await res.json()) as { people?: Person[] }) : null;
					if (rows[i]?.id === p.id) rows[i].people = body?.people ?? [];
				} catch {
					if (rows[i]?.id === p.id) rows[i].people = [];
				}
			})
		).then(() => {
			if (mine.map((p) => p.id).join() === ids) loaded = true;
		});
	});

	const all = $derived(rows.flatMap((r) => (r.people ?? []).map((p) => ({ ...r, person: p }))));
	const word = (status: string) => SIGN_IN_STATUS[status] ?? status;
</script>

<List label="Who can sign in" count={loaded ? all.length : undefined}>
	{#snippet empty()}<EmptyState line={loaded ? 'No client people yet. Invite them from a project.' : 'Loading…'} />{/snippet}
	{#each all as r (r.id + r.person.user_id)}
		<ListRow name={r.person.name} detail={r.person.email ?? ''} next={r.project} testid="sign-in-person">
			{#snippet status()}{#if word(r.person.status)}<Status kind="neutral" text={word(r.person.status)} />{/if}{/snippet}
		</ListRow>
	{/each}
</List>
