// Container health check for the web app: the sign-in page renders (it needs no API call).
// Exit 0 when it answers 200 within five seconds, 1 otherwise.
const port = process.env.PORT || '3000';
try {
	const res = await fetch(`http://127.0.0.1:${port}/sign-in`, {
		redirect: 'manual',
		signal: AbortSignal.timeout(5000)
	});
	process.exit(res.status === 200 ? 0 : 1);
} catch {
	process.exit(1);
}
