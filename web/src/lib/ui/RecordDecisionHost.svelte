<script lang="ts">
	/** The one record dialog of the app, driven by `recordDecision()` (mounted in the root layout). */
	import type { AgreementBody } from '$lib/project/types';
	import RecordDecisionDialog from './RecordDecisionDialog.svelte';
	import { recordState } from './record.svelte';

	function finish(agreement: AgreementBody | null) {
		const current = recordState.current;
		recordState.current = null;
		current?.resolve(agreement);
	}
</script>

<RecordDecisionDialog request={recordState.current} onfinish={finish} />
