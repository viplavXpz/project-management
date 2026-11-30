import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

const PURPOSES = ['review', 'final', 'brief'] as const;
type Purpose = (typeof PURPOSES)[number];

/**
 * A test-only page that mounts the uploader on its own (Plan 3, Task 16), for the browser
 * suite `tests/e2e/media-upload.spec.ts`. It exists only when the server runs with
 * `PUBLIC_TEST_HARNESS=1`; otherwise it is a 404 like any unknown page.
 *
 * Query: `project` (required), `purpose` (review | final | brief, default review), `version`,
 * `slot` (an existing slot id) or `slot_name`.
 */
export const load: PageServerLoad = ({ url }) => {
	if (process.env.PUBLIC_TEST_HARNESS !== '1') error(404, 'Not found');
	const project = url.searchParams.get('project');
	if (!project) error(404, 'Not found');
	const raw = url.searchParams.get('purpose') ?? 'review';
	const purpose: Purpose = (PURPOSES as readonly string[]).includes(raw) ? (raw as Purpose) : 'review';
	const slotId = url.searchParams.get('slot');
	const slotName = url.searchParams.get('slot_name');
	return {
		project,
		purpose,
		versionId: url.searchParams.get('version'),
		slot: slotId ? { id: slotId } : slotName ? { name: slotName } : null
	};
};
