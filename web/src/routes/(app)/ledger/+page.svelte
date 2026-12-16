<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import BookOpenTextIcon from '@lucide/svelte/icons/book-open-text';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch, apiDownload } from '#lib/api/client.js';
	import { toastError, toastSuccess } from '#lib/feedback.js';
	import { formatDate, formatMoney } from '#lib/format.js';
	import type { LedgerEntry } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	let draft = $state({ from: '', before: '', limit: '100' });
	let applied = $state({ from: '', before: '', limit: '100' });
	let entries = $state<LedgerEntry[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let validationError = $state<string | null>(null);
	let exporting = $state(false);

	function toIso(value: string): string | null {
		if (!value) return null;
		const date = new Date(value);
		return Number.isNaN(date.getTime()) ? null : date.toISOString();
	}

	function buildParams(filters: typeof applied, includeLimit: boolean): URLSearchParams {
		const params = new URLSearchParams();
		const from = toIso(filters.from);
		const before = toIso(filters.before);
		if (from) params.set('from', from);
		if (before) params.set('before', before);
		if (includeLimit) params.set('limit', filters.limit);
		return params;
	}

	async function load(id: string, filters: typeof applied, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
			validationError = null;
		}
		try {
			const params = buildParams(filters, true);
			const response = await apiFetch<{ data: LedgerEntry[]; next_cursor: string | null }>(
				`/ledger?${params.toString()}`,
				{ merchantId: id, signal }
			);
			entries = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Ledger refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load ledger');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function validate(filters: typeof applied): string | null {
		const from = filters.from ? toIso(filters.from) : null;
		const before = filters.before ? toIso(filters.before) : null;
		if (filters.from && !from) return 'Enter a valid from date.';
		if (filters.before && !before) return 'Enter a valid before date.';
		if (from && before && from >= before) return 'from must be before before.';
		return null;
	}

	function applyFilters(event: SubmitEvent) {
		event.preventDefault();
		validationError = validate(draft);
		if (validationError) return;
		applied = { ...draft };
	}

	function resetFilters() {
		draft = { from: '', before: '', limit: '100' };
		applied = { ...draft };
		validationError = null;
	}

	async function exportCsv() {
		if (!merchantId || exporting) return;
		const problem = validate(applied);
		if (problem) {
			validationError = problem;
			return;
		}
		exporting = true;
		try {
			const params = buildParams(applied, false);
			const blob = await apiDownload(`/ledger/export?${params.toString()}`, merchantId);
			const url = URL.createObjectURL(blob);
			const link = document.createElement('a');
			link.href = url;
			link.download = 'fluxpay-ledger.csv';
			document.body.appendChild(link);
			link.click();
			link.remove();
			URL.revokeObjectURL(url);
			toastSuccess('Ledger CSV exported');
		} catch (err) {
			toastError(err, 'Could not export ledger');
		} finally {
			exporting = false;
		}
	}

	const appliedKey = $derived(JSON.stringify(applied));
	$effect(() => {
		const id = merchantId;
		const key = appliedKey;
		void key;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, applied, controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Ledger" description="Immutable double-entry postings for the active merchant. Amounts are whole IDR and journals are append-only.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={() => merchantId && load(merchantId, applied, undefined, true)} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
		<Button class="nb-press border-2 border-border shadow-brutal-sm" onclick={exportCsv} disabled={exporting || loading}>
			{#if exporting}<Spinner data-icon="inline-start" />{:else}<DownloadIcon data-icon="inline-start" />{/if}
			Export CSV
		</Button>
	{/snippet}
</PageHeader>

<Panel title="Filters" description="Date filters are UTC timestamps. Export applies the same date range to up to 10,000 entries.">
	<form onsubmit={applyFilters} class="flex flex-col gap-4" novalidate>
		<Field.FieldGroup class="grid gap-3 sm:grid-cols-3">
			<Field.Field>
				<Field.FieldLabel for="ledger-from">From</Field.FieldLabel>
				<Input id="ledger-from" type="datetime-local" bind:value={draft.from} />
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="ledger-before">Before</Field.FieldLabel>
				<Input id="ledger-before" type="datetime-local" bind:value={draft.before} />
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="ledger-limit">Limit</Field.FieldLabel>
				<Input id="ledger-limit" type="number" min="1" max="1000" bind:value={draft.limit} />
				<Field.FieldDescription>1–1000, default 100.</Field.FieldDescription>
			</Field.Field>
		</Field.FieldGroup>
		{#if validationError}<div class="text-sm font-medium text-destructive" role="alert">{validationError}</div>{/if}
		<div class="flex flex-wrap gap-2">
			<Button type="submit" class="border-2 border-border shadow-brutal-sm">Apply filters</Button>
			<Button type="button" variant="outline" onclick={resetFilters} class="border-2 border-border shadow-brutal-sm">Clear</Button>
		</div>
	</form>
</Panel>

{#if error}
	<ErrorAlert {error} title="Could not load ledger" retry={() => merchantId && load(merchantId, applied)} />
{/if}

<Panel title="Ledger entries" description={`Latest ${applied.limit} entries, newest first.`}>
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3, 4, 5, 6] as row (row)}<Skeleton class="h-10" />{/each}
		</div>
	{:else if entries.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><BookOpenTextIcon /></Empty.Media>
				<Empty.Title>No ledger entries in this range</Empty.Title>
				<Empty.Description>Captured payments, confirmed refunds, settlements and payouts appear here after their financial commit.</Empty.Description>
			</Empty.Header>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Created</Table.Head>
					<Table.Head>Source</Table.Head>
					<Table.Head>Posting</Table.Head>
					<Table.Head>Account</Table.Head>
					<Table.Head>Direction</Table.Head>
					<Table.Head class="text-right">Amount</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each entries as entry (entry.id)}
					<Table.Row>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(entry.created_at)}</Table.Cell>
						<Table.Cell>
							<div class="text-xs font-medium">{entry.source_type}</div>
							<div class="break-all font-mono text-[0.7rem] text-muted-foreground">{entry.source_id}</div>
						</Table.Cell>
						<Table.Cell class="text-xs">{entry.posting_kind}</Table.Cell>
						<Table.Cell class="text-xs">{entry.account_type}</Table.Cell>
						<Table.Cell>
							<span class="rounded border border-border px-1.5 py-0.5 font-mono text-[0.7rem] font-semibold">{entry.direction}</span>
						</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(entry.amount, entry.currency)}</Table.Cell>
					</Table.Row>
				{/each}
			</Table.Body>
		</Table.Root>
	{/if}
</Panel>
