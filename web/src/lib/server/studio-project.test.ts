import { describe, expect, it } from 'vitest';
import { loadStudioProject } from './studio-project';

/** A fake `get` that records what was asked and answers the paths it knows. */
function fake(answers: Record<string, unknown>) {
	const asked: string[] = [];
	const get = (async (path: string) => {
		asked.push(path);
		return path in answers ? answers[path] : null;
	}) as Parameters<typeof loadStudioProject>[1];
	return { asked, get };
}
const base = { '/overview': { project: { id: 'p' } }, '/plan': { plan_status: 'draft' }, '/milestones': [] };

describe('what the project page loads for its parts', () => {
	it('loads the brief files and the watermark state for someone who can change it', async () => {
		const { asked, get } = fake({ ...base, '/brief': { files: [{ id: 'f', name: 'Look.pdf' }] }, '/media-settings': { watermark_enabled: true } });
		const data = await loadStudioProject('p', get, new Set(['watermark.manage']), false);
		expect(data.brief).toEqual([{ id: 'f', name: 'Look.pdf' }]);
		expect(data.watermark).toBe(true);
		expect(asked).toContain('/media-settings');
	});
	it('does not ask for the watermark of someone who cannot change it', async () => {
		const { asked, get } = fake({ ...base, '/brief': { files: [] } });
		const data = await loadStudioProject('p', get, new Set(), false);
		expect(data.watermark).toBeNull();
		expect(asked).not.toContain('/media-settings');
	});
	it('keeps a brief it could not read as null, and an off watermark as false', async () => {
		const { get } = fake({ ...base, '/media-settings': { watermark_enabled: false } });
		const data = await loadStudioProject('p', get, new Set(['watermark.manage']), false);
		expect(data.brief).toBeNull();
		expect(data.watermark).toBe(false);
	});
});
