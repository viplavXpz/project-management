import { settingsLines } from '$lib/project-draft/draft';
import type { StudioProject } from '$lib/project/types';

/** The old addresses of the three settings panels: they now scroll to Settings and open it. */
export const SETTINGS_ADDRESSES = ['details', 'sharing', 'media'] as const;
export const opensSettings = (open: string | null | undefined): boolean => !!open && (SETTINGS_ADDRESSES as readonly string[]).includes(open);

/** Which group of fields a line belongs to; each has its own right. */
export type SettingsGroup = 'project' | 'sharing' | 'watermark';
const GROUP: Record<string, SettingsGroup> = {
	round_limit: 'project',
	feedback_send_mode: 'project',
	job_type: 'project',
	share_by: 'sharing',
	qc_required: 'sharing',
	watermark: 'watermark'
};

/** What this person may change today. The server decides the same; nothing changes in a preview. */
export function settingsRights(can: string[], previewing: boolean): Record<SettingsGroup, boolean> {
	const has = (c: string) => !previewing && can.includes(c);
	return { project: has('project.edit'), sharing: has('version.share'), watermark: has('watermark.manage') };
}

/** What each line is about, before its words. */
const LABEL: Record<string, string> = {
	round_limit: 'Review rounds',
	feedback_send_mode: 'Feedback',
	share_by: 'Sharing',
	qc_required: 'QC',
	job_type: 'Kind of project',
	watermark: 'Watermark'
};
export const settingLabel = (key: string): string => LABEL[key] ?? 'Setting';

export interface SettingLine {
	key: string;
	text: string;
	group: SettingsGroup;
	/** The reader may change this line. */
	editable: boolean;
}

/** One line per setting, in Create's words, each marked with whether this reader may change it. */
export function projectSettingLines(
	p: Pick<StudioProject, 'round_limit' | 'round_mode' | 'feedback_send_mode' | 'share_by' | 'qc_required' | 'job_type'>,
	watermark: boolean | null,
	rights: Record<SettingsGroup, boolean>
): SettingLine[] {
	const lines = settingsLines({
		round_limit: p.round_limit,
		round_mode: p.round_mode,
		feedback_send_mode: p.feedback_send_mode,
		share_by: p.share_by,
		qc_required: p.qc_required,
		job_type: p.job_type ?? null
	});
	return [
		...lines.map((l) => ({ ...l, group: GROUP[l.key] ?? 'project', editable: rights[GROUP[l.key] ?? 'project'] })),
		...(watermark === null
			? []
			: [{ key: 'watermark', text: watermark ? 'Watermark on review media' : 'No watermark on review media', group: 'watermark' as const, editable: rights.watermark }])
	];
}
