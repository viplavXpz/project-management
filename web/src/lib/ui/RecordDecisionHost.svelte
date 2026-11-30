<script lang="ts">
	/** The one record dialog of the app, driven by `recordDecision()` (mounted in the root layout). */
	import RecordDecisionDialog from './RecordDecisionDialog.svelte';
	import { recordState } from './record.svelte';

	function finish() {
		const current = recordState.current;
		recordState.current = null;
		current?.resolve();
	}
</script>

<RecordDecisionDialog request={recordState.current} onfinish={finish} />
