export interface User {
	id: string;
	email: string;
	created_at: string;
}

export interface Membership {
	merchant_id: string;
	merchant_name: string;
	role: 'owner' | 'viewer' | string;
}

export interface Me {
	id: string;
	email: string;
	created_at: string;
	memberships: Membership[];
}

export interface Payment {
	id: string;
	order_ref: string;
	amount: number;
	currency: string;
	capture_mode: string;
	description: string | null;
	status: string;
	version: number;
	created_at: string;
	expires_at: string;
}

export interface PaymentCreated extends Payment {
	checkout_url: string;
}

export interface PaymentAttempt {
	id: string;
	status: string;
	created_at: string;
	updated_at: string;
}

export interface RefundTotals {
	reserved: number;
	succeeded: number;
	failed: number;
}

export interface SettlementSummary {
	settlement_state: string;
	gross_amount: number;
	refunded_before_settlement: number;
	settled_amount: number;
	fee_amount: number;
	net_amount: number;
}

export interface PaymentDetail extends Payment {
	attempts: PaymentAttempt[];
	refund_totals: RefundTotals;
	refundable_amount: number;
	settlement_summary: SettlementSummary | null;
}

export interface Refund {
	id: string;
	payment_id: string;
	merchant_id: string;
	amount: number;
	currency: string;
	reason: string | null;
	status: string;
	funding_bucket: string;
	created_at: string;
	updated_at: string;
}

export interface BalanceSummary {
	merchant_id: string;
	currency: string;
	pending: number;
	available: number;
	refund_reserved: number;
	payout_reserved: number;
	as_of: string;
}

export interface LedgerEntry {
	id: string;
	journal_id: string;
	source_type: string;
	source_id: string;
	posting_kind: string;
	account_type: string;
	direction: string;
	amount: number;
	currency: string;
	created_at: string;
}

export interface SettlementItem {
	capture_id: string;
	gross_amount: number;
	refunded_before_settlement: number;
	eligible_amount: number;
	fee_amount: number;
	net_amount: number;
}

export interface Settlement {
	id: string;
	merchant_id: string;
	provider_id: string;
	currency: string;
	eligible_amount: number;
	fee_bps: number;
	fee_amount: number;
	net_amount: number;
	status: string;
	created_at: string;
	updated_at: string;
	items?: SettlementItem[];
}

export interface Payout {
	id: string;
	merchant_id: string;
	amount: number;
	currency: string;
	status: string;
	created_at: string;
	updated_at: string;
}

export interface WebhookEndpoint {
	id: string;
	merchant_id: string;
	url: string;
	event_types: string[];
	enabled: boolean;
	created_at: string;
	updated_at: string | null;
}

export interface WebhookEndpointSecret extends WebhookEndpoint {
	secret: string;
}

export interface WebhookAttempt {
	id: string;
	delivery_id: string;
	attempt_no: number;
	outcome: string;
	status_code: number | null;
	error: string | null;
	duration_ms: number | null;
	created_at: string;
}

export interface WebhookDelivery {
	id: string;
	endpoint_id: string;
	event_id: string;
	event_type: string;
	status: string;
	attempts: number;
	last_status_code: number | null;
	last_error: string | null;
	created_at: string;
	updated_at: string;
	delivered_at: string | null;
}

export interface WebhookDeliveryDetail {
	delivery: WebhookDelivery;
	attempts: WebhookAttempt[];
}

export interface AnalyticsTotals {
	intents: number;
	succeeded: number;
	unresolved: number;
	volume: number;
	succeeded_volume: number;
	success_rate: number | null;
}

export interface AnalyticsBucket extends AnalyticsTotals {
	bucket_start: string;
}

export interface AnalyticsSummary {
	as_of: string;
	from: string;
	before: string;
	bucket: string;
	totals: AnalyticsTotals;
	buckets: AnalyticsBucket[];
}

export interface RoutingProvider {
	id: string;
	enabled: boolean;
	priority: number;
	overridden?: boolean;
	capabilities: { method: string; capture_mode: string }[];
}

export interface RoutingView {
	version: number;
	source?: string;
	selection: string;
	providers: RoutingProvider[];
}

export interface ApiKey {
	id: string;
	merchant_id: string;
	prefix: string;
	scopes: string[];
	created_at: string;
	revoked_at: string | null;
}

export interface CreatedApiKey extends ApiKey {
	token: string;
}

export interface Merchant {
	id: string;
	name: string;
	email: string;
	address?: string | null;
	phone_number?: string | null;
	website?: string | null;
	created_at: string;
}

export interface MerchantMember {
	user_id: string;
	email: string;
	role: string;
}

export interface ReconciliationCase {
	id: string;
	case_key: string;
	case_type: string;
	severity: string;
	provider_id: string | null;
	merchant_id: string | null;
	entity_type: string | null;
	entity_id: string | null;
	status: string;
	evidence: unknown;
	resolution_reason: string | null;
	resolved_by: string | null;
	created_at: string;
	updated_at: string;
	last_checked_at: string | null;
	resolved_at: string | null;
}

export interface ProviderJob {
	operation_id: string;
	provider_id: string;
	operation_type: string | null;
	operation_status: string;
	state: string;
	attempts: number;
	available_at: string;
	lease_until: string | null;
}

export interface DurableJob {
	id: string;
	kind: string;
	logical_id: string;
	state: string;
	attempts: number;
	available_at: string;
	lease_until: string | null;
	last_error: string | null;
}

export interface AuditEvent {
	id: string;
	actor_type: string;
	actor_id: string | null;
	action: string;
	resource_type: string | null;
	resource_id: string | null;
	reason: string | null;
	metadata: unknown;
	created_at: string;
}

export interface ListResponse<T> {
	data: T[];
	next_cursor: string | null;
}

export interface ApiEnvelope<T> {
	success: boolean;
	data: T;
}

export interface OpsProvider {
	id: string;
	base_url: string;
	enabled: boolean;
	priority: number;
	capabilities: { method: string; capture_mode: string }[];
}

export interface OpsProviders {
	version: number;
	providers: OpsProvider[];
}

export interface OpsJobs {
	provider_jobs: ProviderJob[];
	jobs: DurableJob[];
}
