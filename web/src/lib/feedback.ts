import { toast } from 'svelte-sonner';
import { ApiError, describeError } from './api/errors';
import { copyText } from './format';

export function toastError(error: unknown, title = 'Request failed') {
	const requestId = error instanceof ApiError ? error.requestId : null;
	const code = error instanceof ApiError ? error.code : null;
	const description = [describeError(error), code, requestId ? `Request ${requestId}` : null]
		.filter(Boolean)
		.join(' · ');
	toast.error(title, {
		description: description || undefined,
		action: requestId
			? {
					label: 'Copy ID',
					onClick: () => {
						void copyText(requestId).then((ok) => {
							if (ok) toast.success('Request ID copied');
						});
					}
				}
			: undefined
	});
}

export function toastSuccess(title: string, description?: string) {
	toast.success(title, { description });
}

export function toastInfo(title: string, description?: string) {
	toast.info(title, { description });
}

export function toastPending(title: string, description?: string) {
	toast.info(title, { description });
}

export async function copyWithToast(value: string, label = 'Copied') {
	const ok = await copyText(value);
	if (ok) toastSuccess(`${label} copied`);
	else toastError(new Error('Clipboard is unavailable'), 'Copy failed');
}
