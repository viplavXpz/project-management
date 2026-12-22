import { describe, expect, it } from 'vitest';
import { opensSettings, projectSettingLines, settingsRights } from './settings-part';

const project = { round_limit: 3, round_mode: 'milestone' as const, feedback_send_mode: 'client_lead_only', share_by: 'lead', qc_required: true, job_type: '3D film' };

describe('who may change which line', () => {
	it('each right opens only its own lines', () => {
		const lines = projectSettingLines(project, true, settingsRights(['version.share'], false));
		const editable = lines.filter((l) => l.editable).map((l) => l.key);
		expect(editable).toEqual(['share_by', 'qc_required']);
	});
	it('the lead with every right may change all of them', () => {
		const lines = projectSettingLines(project, false, settingsRights(['project.edit', 'version.share', 'watermark.manage'], false));
		expect(lines.every((l) => l.editable)).toBe(true);
		expect(lines.map((l) => l.key)).toEqual(['round_limit', 'feedback_send_mode', 'share_by', 'qc_required', 'job_type', 'watermark']);
	});
	it('a preview or a reader without rights changes nothing', () => {
		for (const r of [settingsRights(['project.edit', 'version.share', 'watermark.manage'], true), settingsRights([], false)]) {
			expect(projectSettingLines(project, true, r).some((l) => l.editable)).toBe(false);
		}
	});
	it('uses Create\'s words, with the round mode', () => {
		const lines = projectSettingLines(project, null, settingsRights([], false));
		expect(lines.map((l) => l.text)).toEqual([
			'3 review rounds on each review milestone',
			'Only client leads send feedback',
			'The Lead Artist shares versions',
			'QC by a colleague first',
			'3D film'
		]);
	});
	it('says the watermark only when the page knows it', () => {
		expect(projectSettingLines(project, null, settingsRights([], false)).some((l) => l.key === 'watermark')).toBe(false);
		expect(projectSettingLines(project, false, settingsRights([], false)).at(-1)?.text).toBe('No watermark on review media');
	});
});

describe('old addresses', () => {
	it('details, sharing and media open Settings; rounds and delays do not', () => {
		expect(['details', 'sharing', 'media'].every(opensSettings)).toBe(true);
		expect(['rounds', 'delays', 'people', '', null, undefined].some(opensSettings)).toBe(false);
	});
});
