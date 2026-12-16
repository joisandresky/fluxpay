const moneyFormatter = new Intl.NumberFormat('id-ID', {
	style: 'currency',
	currency: 'IDR',
	maximumFractionDigits: 0
});

export function formatMoney(amount: number, currency = 'IDR'): string {
	if (currency !== 'IDR') return `${currency} ${amount}`;
	return moneyFormatter.format(amount);
}

export function formatDate(value: string | null | undefined): string {
	if (!value) return '—';
	const date = new Date(value);
	if (Number.isNaN(date.getTime())) return value;
	return date.toLocaleString('en-GB', {
		year: 'numeric',
		month: 'short',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		second: '2-digit'
	});
}

export function formatDateOnly(value: string | null | undefined): string {
	if (!value) return '—';
	const date = new Date(value);
	if (Number.isNaN(date.getTime())) return value;
	return date.toLocaleDateString('en-GB', {
		year: 'numeric',
		month: 'short',
		day: '2-digit'
	});
}

export function formatPercent(rate: number | null | undefined, digits = 1): string {
	if (rate === null || rate === undefined) return '—';
	return `${(rate * 100).toFixed(digits)}%`;
}

export function statusLabel(status: string): string {
	return status
		.split('_')
		.map((part) => part.charAt(0) + part.slice(1).toLowerCase())
		.join(' ');
}

export type StatusTone = 'success' | 'pending' | 'danger' | 'neutral' | 'accent';

export function statusTone(status: string): StatusTone {
	const value = status.toUpperCase();
	if (['SUCCEEDED', 'SUCCESS', 'APPLIED', 'DONE', 'RESOLVED', 'ENABLED', 'ACTIVE', 'PAID'].includes(value)) {
		return 'success';
	}
	if (['REQUESTED', 'PROCESSING', 'UNKNOWN', 'PENDING', 'AUTHORIZED', 'INVESTIGATING', 'RETRY_WAIT', 'OPEN', 'REQUIRES_PAYMENT', 'CLAIMED'].includes(value)) {
		return 'pending';
	}
	if (['FAILED', 'DECLINED', 'DEAD', 'REVOKED', 'DISABLED', 'QUARANTINED'].includes(value)) {
		return 'danger';
	}
	if (['CAPTURED', 'SETTLED', 'VOIDED', 'CANCELED', 'EXPIRED'].includes(value)) {
		return 'neutral';
	}
	return 'neutral';
}

export async function copyText(value: string): Promise<boolean> {
	try {
		await navigator.clipboard.writeText(value);
		return true;
	} catch {
		return false;
	}
}

export function idempotencyKey(prefix = 'ui'): string {
	if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) {
		return `${prefix}-${crypto.randomUUID()}`;
	}
	return `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

export function excerpt(value: string, max = 14): string {
	if (value.length <= max) return value;
	return `${value.slice(0, 6)}…${value.slice(-6)}`;
}

export function downloadBlob(blob: Blob, filename: string) {
	const url = URL.createObjectURL(blob);
	const link = document.createElement('a');
	link.href = url;
	link.download = filename;
	document.body.appendChild(link);
	link.click();
	link.remove();
	URL.revokeObjectURL(url);
}
