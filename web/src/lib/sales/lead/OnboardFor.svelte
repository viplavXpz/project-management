<script lang="ts">
	/**
	 * Onboarding opened from outside the company page: "Company onboarded" chosen in the status
	 * picker or in Parked "Close as…" (review P4). Set `companyId` to open it: it reads the
	 * company's check, then shows the onboarding dialog; closing it sets `companyId` back to null.
	 */
	import { api } from '$lib/api/client';
	import { toast } from '$lib/ui/toast.svelte';
	import OnboardDialog from './OnboardDialog.svelte';
	import type { OnboardCheck } from './onboard';

	let { companyId = $bindable(null), ondone }: {
		companyId?: string | null;
		/** The company was onboarded (its people are now at Company onboarded). */
		ondone?: (projectId: string) => void;
	} = $props();

	let check = $state<OnboardCheck | null>(null);
	let open = $state(false);

	$effect(() => {
		const id = companyId;
		if (id && !check) void load(id);
	});

	async function load(id: string) {
		try {
			const res = await api(fetch, `/api/sales/onboard/${id}/check`);
			if (id !== companyId) return;
			if (!res.ok) {
				toast('Onboarding could not be opened. Open the company and use Mark onboarded.', 'error');
				companyId = null;
				return;
			}
			const c = (await res.json()) as OnboardCheck;
			if (c.already_onboarded) {
				toast(`${c.company_name} is already onboarded.`, 'warning');
				companyId = null;
				return;
			}
			check = c;
			open = true;
		} catch {
			toast('We could not reach the server. Check your connection and try again.', 'error');
			companyId = null;
		}
	}

	// Closed (saved or cancelled): ready for the next time.
	$effect(() => {
		if (!open && check) {
			check = null;
			companyId = null;
		}
	});
</script>

{#if check && companyId}
	<OnboardDialog bind:open {companyId} {check} ondone={(p) => ondone?.(p)} />
{/if}
