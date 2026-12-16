<script lang="ts">
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import * as Table from '#lib/components/ui/table/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';

	const baseUrl = 'http://127.0.0.1:8080';
	const examples = [
		{
			title: 'Create payment intent',
			label: 'payments:write',
			curl: `curl -X POST "${baseUrl}/api/v1/payments" \\\n  -H "Authorization: Bearer $FLUXPAY_API_KEY" \\\n  -H "Idempotency-Key: order-001-create" \\\n  -H "Content-Type: application/json" \\\n  -d '{"order_ref":"order_001","amount":150000,"currency":"IDR","capture_mode":"AUTOMATIC","description":"Demo purchase"}'`
		},
		{
			title: 'Retrieve payment and attempts',
			label: 'payments:read',
			curl: `curl "${baseUrl}/api/v1/payments/$PAYMENT_ID" \\\n  -H "Authorization: Bearer $FLUXPAY_API_KEY"`
		},
		{
			title: 'Manual capture after authorization',
			label: 'payments:write',
			curl: `curl -X POST "${baseUrl}/api/v1/payments/$PAYMENT_ID/capture" \\\n  -H "Authorization: Bearer $FLUXPAY_API_KEY"`
		},
		{
			title: 'Cancel or void a payment',
			label: 'payments:write',
			curl: `curl -X POST "${baseUrl}/api/v1/payments/$PAYMENT_ID/cancel" \\\n  -H "Authorization: Bearer $FLUXPAY_API_KEY"`
		},
		{
			title: 'Request a partial refund',
			label: 'refunds:write',
			curl: `curl -X POST "${baseUrl}/api/v1/payments/$PAYMENT_ID/refunds" \\\n  -H "Authorization: Bearer $FLUXPAY_API_KEY" \\\n  -H "Idempotency-Key: refund-001" \\\n  -H "Content-Type: application/json" \\\n  -d '{"amount":50000,"reason":"requested_by_customer"}'`
		},
		{
			title: 'Request a payout',
			label: 'payouts:write',
			curl: `curl -X POST "${baseUrl}/api/v1/payouts" \\\n  -H "Authorization: Bearer $FLUXPAY_API_KEY" \\\n  -H "Idempotency-Key: payout-001" \\\n  -H "Content-Type: application/json" \\\n  -d '{"amount":98000}'`
		}
	];

	const endpoints = [
		['POST', '/api/v1/payments', 'Create intent + hosted checkout link (Idempotency-Key required)'],
		['GET', '/api/v1/payments', 'Cursor list with status/order_ref/date filters'],
		['GET', '/api/v1/payments/{id}', 'Detail with attempts, refund totals, settlement summary'],
		['POST', '/api/v1/payments/{id}/capture', 'Queue full capture after manual authorization'],
		['POST', '/api/v1/payments/{id}/cancel', 'Cancel immediately or queue provider void'],
		['POST', '/api/v1/payments/{id}/refunds', 'Reserve/request partial or full refund'],
		['GET', '/api/v1/refunds', 'List refunds and statuses'],
		['GET', '/api/v1/balances', 'Pending, available, refund-reserved, payout-reserved buckets'],
		['GET', '/api/v1/ledger', 'Journal entries; /api/v1/ledger/export returns formula-safe CSV'],
		['GET', '/api/v1/settlements', 'Settlement history and fee/net breakdown'],
		['POST', '/api/v1/payouts', 'Reserve/request simulated payout'],
		['GET', '/api/v1/analytics', 'Cohort volume, counts, success rate and as_of'],
		['GET', '/api/v1/routing', 'Read-only sanitized provider priorities/capabilities'],
		['POST', '/api/v1/webhook-endpoints', 'Configure allowlisted signed webhook endpoint'],
		['POST', '/api/v1/webhook-deliveries/{id}/replay', 'Replay a failed logical event'],
		['POST', '/api/v1/provider-webhooks/{provider}', 'Signed raw-body provider callback inbox']
	];

	const scopes = [
		'payments:read',
		'payments:write',
		'refunds:read',
		'refunds:write',
		'balances:read',
		'payouts:read',
		'payouts:write',
		'webhooks:manage'
	];
</script>

<PageHeader
	title="API reference"
	description="Sandbox integration contracts and copyable curl examples. All amounts are integer IDR; no real money moves."
/>

<Panel title="Authentication" description="Use a scoped Bearer API key for server-to-server calls. Amounts are whole rupiah.">
	<div class="flex flex-col gap-3 text-sm">
		<div class="flex flex-wrap gap-2">
			{#each scopes as scope (scope)}
				<Badge variant="secondary" class="border border-border font-mono text-[0.7rem]">{scope}</Badge>
			{/each}
		</div>
		<p class="text-muted-foreground">
			Send <code class="font-mono">Authorization: Bearer fp_test_...</code> with the minimum required scope.
			Financial create/refund/payout requests require an <code class="font-mono">Idempotency-Key</code> header;
			replaying the same key and payload returns the original response. A <code class="font-mono">202</code>
			means accepted/pending, not provider-confirmed success — poll the resource GET. Dashboard cookie requests use
			<code class="font-mono">merchant_id</code> and enforce owner/viewer roles plus CSRF <code class="font-mono">Origin</code> checks.
			Full OpenAPI 3.1 contract: <code class="font-mono">docs/openapi.yaml</code> in the repository.
		</p>
	</div>
</Panel>

<Panel title="Endpoints" description="Primary sandbox API routes. Operator routes live under /api/v1/ops with a separate operator token.">
	<Table.Root>
		<Table.Header>
			<Table.Row>
				<Table.Head>Method</Table.Head>
				<Table.Head>Path</Table.Head>
				<Table.Head>Purpose</Table.Head>
			</Table.Row>
		</Table.Header>
		<Table.Body>
			{#each endpoints as [method, route, purpose] (`${method} ${route}`)}
				<Table.Row>
					<Table.Cell><Badge variant="outline" class="border border-border font-mono text-[0.65rem]">{method}</Badge></Table.Cell>
					<Table.Cell class="font-mono text-xs">{route}</Table.Cell>
					<Table.Cell class="text-sm text-muted-foreground">{purpose}</Table.Cell>
				</Table.Row>
			{/each}
		</Table.Body>
	</Table.Root>
</Panel>

<div class="grid gap-4 lg:grid-cols-2">
	{#each examples as example (example.title)}
		<Panel title={example.title} description={`Scope: ${example.label}`}>
			<div class="flex flex-col gap-2">
				<div class="flex justify-end">
					<CopyButton value={example.curl} label={`Copy ${example.title} curl`} showLabel />
				</div>
				<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
				<pre tabindex="0" class="max-w-full overflow-x-auto rounded border-2 border-border bg-muted p-3 font-mono text-xs">{example.curl}</pre>
			</div>
		</Panel>
	{/each}
</div>
