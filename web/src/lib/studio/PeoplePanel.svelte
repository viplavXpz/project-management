<!--
	Everyone on the project, on the People page: the studio people working on it first, then the
	client's people (role, invitation, remove) with who the client sees as their contact, and
	inviting someone behind a button. Sections the reader may not see are not there.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import { projectCaps } from '$lib/project/versions';
	import type { ContactView, PeopleStudio, StudioProjectPerson } from '$lib/project/types';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import ClientPeoplePart from './ClientPeoplePart.svelte';
	import { leadsProject, removable } from './people';

	let {
		projectId,
		client,
		people,
		studioPeople,
		contact,
		decisionWaits,
		canRecord,
		ready,
		lead = null,
		me = '',
		dirty = $bindable(false)
	}: {
		projectId: string;
		/** The client company. */
		client: string;
		/** The client's people; null without the right to invite. */
		people: PeopleStudio | null;
		studioPeople: StudioProjectPerson[] | null;
		contact: ContactView | null;
		/** A plan or a date change waits for the client's decision. */
		decisionWaits: boolean;
		canRecord: boolean;
		ready: boolean;
		/** UX 10.9: who leads the project, for whoever does not see the studio list. */
		lead?: { user_id: string; name: string } | null;
		/** The reader. */
		me?: string;
		dirty?: boolean;
	} = $props();
	/** UX 10.7: what someone is on this project, after their role. */
	const tags = (p: StudioProjectPerson) =>
		[p.role_name, p.creator ? 'made this project' : '', p.contact ? 'the client’s contact' : ''].filter(Boolean).join(', ');
	const members = $derived((studioPeople ?? []).some((p) => !p.reaches_all));
	/** Whether the reader leads the project, the only one who may take studio people off it (B16). */
	const leads = $derived(
		leadsProject(
			(studioPeople ?? []).find((p) => p.user_id === me),
			projectCaps(page.data.me ?? null, projectId),
			new Set(page.data.me?.studio_caps ?? [])
		)
	);

	/** Round 6 (7.2): a reader who does not lead the project sees no client block (B16), so the list
	 *  says who leads it and handles the client. With nobody named, B4: Admins and Lead Artists. */
	const leadLine = $derived(
		leads
			? ''
			: lead && lead.user_id !== me
				? `${lead.name} leads this project and handles the client.`
				: lead
					? ''
					: 'An Admin or a Lead Artist leads this project and handles the client.'
	);

	const mutator = useMutator();
	let listMessage = $state('');

	async function removeStudio(p: StudioProjectPerson) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Remove ${p.name} from this project?`,
			body: 'They lose access to this project straight away and are taken off its milestones and tasks. Assigning them work again gives access back.',
			confirmLabel: 'Remove from project',
			cancelLabel: 'Keep them',
			danger: true
		});
		if (ok) {
			listMessage = '';
			listMessage = messageOf(
				await mutator.run(() => sendJson(fetch, 'DELETE', `/api/projects/${projectId}/studio-people/${p.user_id}`), { done: `${p.name} was removed from the project.` }),
				{ confirmed: true }
			);
		}
	}
</script>

{#if studioPeople}
	<section aria-labelledby="people-studio-h">
		<h2 id="people-studio-h">Studio people on this project</h2>
		{#if leadLine}<p data-testid="project-lead-line">{leadLine}</p>{/if}
		{#if studioPeople.length === 0}
			<p class="small">Nobody is assigned work here yet.</p>
		{:else}
			<ul>
				{#each studioPeople as p (p.user_id)}
					<li data-testid="studio-person">
						<div class="who"><strong>{p.name}</strong><span class="small">{tags(p)}{#if p.is_freelancer && !/freelancer/i.test(p.role_name)}, freelancer{/if}</span></div>
						{#if removable(p, leads)}
							<OverflowMenu label="More for {p.name}" items={[{ label: 'Remove from project', danger: true, onselect: () => void removeStudio(p) }]} />
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
		{#if members}<p class="small">Artists and freelancers lose access with their last work here.</p>{/if}
		<FormMessage message={listMessage} />
	</section>
{:else if lead}
	<section aria-labelledby="people-lead-h" data-testid="project-lead">
		<h2 id="people-lead-h">{lead.user_id === me ? 'You lead this project' : 'Your lead'}</h2>
		{#if lead.user_id !== me}<p><strong>{lead.name}</strong> leads this project. Ask them about the plan, the client and what to work on.</p>{/if}
	</section>
{/if}

<ClientPeoplePart {projectId} {client} {people} {contact} {decisionWaits} {canRecord} {ready} addLabel="Invite someone" heading={client} bind:dirty />

<style>
	section {
		margin: 0 0 var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: var(--space-1) 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.who {
		flex: 1;
		min-width: 0;
		display: grid;
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
