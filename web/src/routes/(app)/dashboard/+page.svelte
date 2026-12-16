<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Card from '#lib/components/ui/card/index.js';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { ToggleGroup, ToggleGroupItem } from '#lib/components/ui/toggle-group/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo } from '#lib/feedback.js';
	import { formatDate, formatDateOnly, formatMoney, formatPercent } from '#lib/format.js';
	import type { AnalyticsSummary, ApiEnvelope, Payment } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	let range = $state<'7d' | '30d' | '90d' | 'custom'>('30d');
	let customFrom = $state('');
	let customBefore = $state('');
	let rangeError = $state<string | null>(null);
	let analytics = $state<AnalyticsSummary | null>(null);
	let recent = $state<Payment[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let lastLoad = $state<number>(0);

	const activeQuery = $derived.by(() => {
		let fromDate: Date;
		let beforeDate: Date;
		if (range === 'custom') {
			const from = new Date(customFrom);
			const before = new Date(customBefore);
			if (!customFrom || !customBefore || Number.isNaN(from.getTime()) || Number.isNaN(before.getTime())) {
				return { query: null, error: 'Enter valid custom from and before timestamps.' };
			}
			if (from >= before) {
				return { query: null, error: 'Custom from must be before before.' };
			}
			fromDate = from;
			beforeDate = before;
		} else {
			beforeDate = new Date();
			const days = range === '7d' ? 7 : range === '30d' ? 30 : 90;
			fromDate = new Date(beforeDate.getTime() - days * 24 * 60 * 60 * 1000);
		}
		return {
			query: `from=${encodeURIComponent(fromDate.toISOString())}&before=${encodeURIComponent(beforeDate.toISOString())}&bucket=day`,
			error: null as string | null
		};
	});

	async function load(id: string, query: string, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const [analyticsResponse, paymentsResponse] = await Promise.all([
				apiFetch<ApiEnvelope<AnalyticsSummary>>(`/analytics?${query}`, { merchantId: id, signal }),
				apiFetch<{ data: Payment[]; next_cursor: string | null }>('/payments?limit=5', { merchantId: id, signal })
			]);
			analytics = analyticsResponse.data;
			recent = paymentsResponse.data;
			lastLoad = Date.now();
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) {
				toastError(err, 'Dashboard refresh failed');
			} else {
				error = err;
				toastError(err, 'Could not load dashboard');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		const query = activeQuery.query;
		if (!query) {
			rangeError = activeQuery.error;
			return;
		}
		toastInfo('Refreshing dashboard');
		void load(merchantId, query);
	}

	$effect(() => {
		const id = merchantId;
		const result = activeQuery;
		if (!browser || !id) return;
		rangeError = result.error;
		if (!result.query) {
			loading = false;
			return;
		}
		const controller = new AbortController();
		void load(id, result.query, controller.signal);
		return () => controller.abort();
	});

	const totals = $derived(analytics?.totals ?? null);
	const maxBucketCount = $derived(
		Math.max(1, ...(analytics?.buckets.map((bucket) => bucket.intents) ?? [1]))
	);
</script>

<PageHeader title="Dashboard" description={`Overview for ${page.data.activeMerchant?.merchant_name ?? 'your merchant'}. All money is sandbox-simulated.`}>
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<ErrorAlert {error} title="Could not load dashboard" retry={refresh} />
{/if}

<div class="flex flex-wrap items-center justify-between gap-2">
	<ToggleGroup type="single" value={range} onValueChange={(value) => { if (value) range = value as '7d' | '30d' | '90d' | 'custom'; }} variant="outline" class="border-2 border-border bg-card shadow-brutal-sm">
		<ToggleGroupItem value="7d">7 days</ToggleGroupItem>
		<ToggleGroupItem value="30d">30 days</ToggleGroupItem>
		<ToggleGroupItem value="90d">90 days</ToggleGroupItem>
		<ToggleGroupItem value="custom">Custom</ToggleGroupItem>
	</ToggleGroup>
	<span class="text-xs text-muted-foreground">
		{#if analytics}as of {formatDate(analytics.as_of)} · cohort {formatDateOnly(analytics.from)} → {formatDateOnly(analytics.before)}{/if}
	</span>
</div>

{#if range === 'custom'}
	<div class="grid gap-3 rounded-lg border-2 border-border bg-card p-4 shadow-brutal-sm sm:grid-cols-2">
		<Field.Field data-invalid={rangeError ? 'true' : undefined}>
			<Field.FieldLabel for="analytics-from">From (UTC)</Field.FieldLabel>
			<Input id="analytics-from" type="datetime-local" bind:value={customFrom} />
		</Field.Field>
		<Field.Field data-invalid={rangeError ? 'true' : undefined}>
			<Field.FieldLabel for="analytics-before">Before (UTC)</Field.FieldLabel>
			<Input id="analytics-before" type="datetime-local" bind:value={customBefore} />
		</Field.Field>
		{#if rangeError}<div class="text-sm font-medium text-destructive sm:col-span-2" role="alert">{rangeError}</div>{/if}
	</div>
{/if}

<div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
	{#if loading && !analytics}
		{#each [1, 2, 3, 4] as item (item)}
			<Skeleton class="h-28 rounded-lg border-2 border-border" />
		{/each}
	{:else if totals}
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Created volume</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatMoney(totals.volume)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">Total amount of intents created in the cohort.</Card.Content>
		</Card.Root>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Intents</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{totals.intents}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">{totals.unresolved} unresolved in denominator.</Card.Content>
		</Card.Root>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Success rate</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatPercent(totals.success_rate)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">{totals.succeeded} succeeded / {totals.intents} intents created in cohort.</Card.Content>
		</Card.Root>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Succeeded volume</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatMoney(totals.succeeded_volume)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">Captured intents in the cohort.</Card.Content>
		</Card.Root>
	{:else}
		<div class="text-sm text-muted-foreground">No analytics available.</div>
	{/if}
</div>

<div class="grid gap-4 lg:grid-cols-5">
	<Panel class="lg:col-span-3" title="Daily buckets" description="UTC day buckets for the selected cohort.">
		{#if loading && !analytics}
			<div class="flex flex-col gap-2">
				{#each [1, 2, 3, 4] as row (row)}<Skeleton class="h-8" />{/each}
			</div>
		{:else if analytics && analytics.buckets.length > 0}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Day</Table.Head>
						<Table.Head>Intents</Table.Head>
						<Table.Head>Success</Table.Head>
						<Table.Head>Rate</Table.Head>
						<Table.Head class="text-right">Volume</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each analytics.buckets as bucket (bucket.bucket_start)}
						<Table.Row>
							<Table.Cell class="font-mono text-xs">{formatDateOnly(bucket.bucket_start)}</Table.Cell>
							<Table.Cell>
								<div class="flex items-center gap-2">
									<span class="font-mono text-xs tabular">{bucket.intents}</span>
									<span class="hidden h-2 w-20 overflow-hidden rounded-full border border-border bg-muted sm:inline-block" aria-hidden="true">
										<span class="block h-full bg-primary" style={`width: ${Math.max(4, Math.round((bucket.intents / maxBucketCount) * 100))}%`}></span>
									</span>
								</div>
							</Table.Cell>
							<Table.Cell class="font-mono text-xs">{bucket.succeeded}</Table.Cell>
							<Table.Cell class="font-mono text-xs">{formatPercent(bucket.success_rate)}</Table.Cell>
							<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(bucket.volume)}</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		{:else}
			<Empty.Root>
				<Empty.Header>
					<Empty.Media variant="icon"><CreditCardIcon /></Empty.Media>
					<Empty.Title>No activity in this range</Empty.Title>
					<Empty.Description>Try a wider date range or create a payment through the merchant API.</Empty.Description>
				</Empty.Header>
			</Empty.Root>
		{/if}
	</Panel>

	<Panel class="lg:col-span-2" title="Recent payments" description="Latest 5 intents for this merchant.">
		{#snippet actions()}
			<Button variant="outline" size="sm" href="/payments" class="border-2 border-border shadow-brutal-sm">
				All payments<ArrowUpRightIcon data-icon="inline-end" />
			</Button>
		{/snippet}
		{#if loading && recent.length === 0}
			<div class="flex flex-col gap-2">
				{#each [1, 2, 3] as row (row)}<Skeleton class="h-10" />{/each}
			</div>
		{:else if recent.length === 0}
			<Empty.Root>
				<Empty.Header>
					<Empty.Media variant="icon"><CreditCardIcon /></Empty.Media>
					<Empty.Title>No payments yet</Empty.Title>
					<Empty.Description>Create an intent with a scoped API key or the sample merchant, then refresh this page.</Empty.Description>
				</Empty.Header>
			</Empty.Root>
		{:else}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Order</Table.Head>
						<Table.Head class="text-right">Amount</Table.Head>
						<Table.Head>Status</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each recent as payment (payment.id)}
						<Table.Row>
							<Table.Cell>
								<a class="font-medium underline-offset-4 hover:underline" href={`/payments/${payment.id}`}>{payment.order_ref}</a>
								<div class="font-mono text-[0.7rem] text-muted-foreground">{formatDate(payment.created_at)}</div>
							</Table.Cell>
							<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(payment.amount)}</Table.Cell>
							<Table.Cell><StatusBadge status={payment.status} /></Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		{/if}
	</Panel>
</div>
