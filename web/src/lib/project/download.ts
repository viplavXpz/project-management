/** Downloading one file of a project (either side): a logged link, then the browser saves it. */
import { api } from '$lib/api/client';
import { DOWNLOAD_UNAVAILABLE, clickDownload, saveFromUrl } from '$lib/media/download';
import type { DownloadLink } from '$lib/media/types';
import { downloadPath } from '$lib/project/files';
import { messageOf, type Mutator } from '$lib/ui/mutate.svelte';

/** '' when the browser started saving, else the sentence to show. The page never navigates. */
export async function downloadFile(mutator: Mutator, project: string, file: string): Promise<string> {
	let problem = '';
	const result = await mutator.run<DownloadLink>(() => api(fetch, downloadPath(project, file), { method: 'POST' }), {
		invalidate: false,
		onOk: async (link) => {
			if (!link?.url || (await saveFromUrl(link.url, { fetch, open: clickDownload })) === 'unavailable')
				problem = DOWNLOAD_UNAVAILABLE;
		}
	});
	return problem || messageOf(result);
}
