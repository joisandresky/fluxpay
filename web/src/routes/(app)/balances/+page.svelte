<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Card from '#lib/components/ui/card/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import WalletIcon from '@lucide/svelte/icons/wallet';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo } from '#lib/feedback.js';
	import { formatDate, formatMoney } from '#lib/format.js';
	import type { ApiEnvelope, BalanceSummary } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	let balances = $state<BalanceSummary | null>(null);
	let loading = $state(true);
	let error = $state<unknown>(null);

	async function load(id: string, signal?: AbortSignal) {
		loading = true;
		error = null;
		try {
			const response = await apiFetch<ApiEnvelope<BalanceSummary>>('/balances', { merchantId: id, signal });
			balances = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			error = err;
			toastError(err, 'Could not load balances');
		} finally {
			if (!signal?.aborted) loading = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing balances');
		void load(merchantId);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, controller.signal);
		return () => controller.abort();
	});

	const total = $derived(
		balances ? balances.pending + balances.available + balances.refund_reserved + balances.payout_reserved : 0
	);
</script>

<PageHeader title="Balances" description="Merchant liability buckets derived from immutable ledger postings. Balances are read from the primary database.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<ErrorAlert {error} title="Could not load balances" retry={refresh} />
{/if}

<div class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
	{#if loading && !balances}
		{#each [1, 2, 3, 4] as item (item)}<Skeleton class="h-28 rounded-lg border-2 border-border" />{/each}
	{:else if balances}
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Pending</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatMoney(balances.pending, balances.currency)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">Captured funds waiting for settlement, net of pre-settlement refund reservations.</Card.Content>
		</Card.Root>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Available</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatMoney(balances.available, balances.currency)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">Settled merchant funds available for payouts and post-settlement refunds.</Card.Content>
		</Card.Root>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Refund reserved</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatMoney(balances.refund_reserved, balances.currency)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">Refund requests currently reserved until provider confirmation or definitive failure.</Card.Content>
		</Card.Root>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Payout reserved</Card.Description>
				<Card.Title class="font-mono text-2xl font-bold tabular">{formatMoney(balances.payout_reserved, balances.currency)}</Card.Title>
			</Card.Header>
			<Card.Content class="pt-0 text-xs text-muted-foreground">Payout requests currently reserved until provider confirmation or definitive failure.</Card.Content>
		</Card.Root>
	{:else}
		<div class="text-sm text-muted-foreground">No balance data.</div>
	{/if}
</div>

{#if balances}
	<div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border-2 border-border bg-card p-4 shadow-brutal-sm">
		<div class="flex items-center gap-2 text-sm">
			<WalletIcon class="size-4" />
			<span class="text-muted-foreground">Sum of merchant buckets</span>
			<span class="font-mono font-bold tabular">{formatMoney(total, balances.currency)}</span>
		</div>
		<span class="text-xs text-muted-foreground">as of {formatDate(balances.as_of)}</span>
	</div>
{/if}
