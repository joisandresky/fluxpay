use fluxpay_core::{
    application::errors::CoreRepositoryError,
    domain::payment::{PaymentAttemptStatus, PaymentStatus},
};
use serde_json::json;
use sqlx::{Postgres, Transaction};
use ulid::Ulid;

use crate::{
    events::{append_outbox, record_audit},
    ledger::{
        Direction, PostingLine, clearing_account, db_error, ensure_merchant_accounts,
        ensure_platform_accounts, post_journal,
    },
    repositories::{
        pg_payment_repo::{LockedIntent, PgPaymentRepository},
        pg_provider_jobs::{OperationRequest, PgProviderJobs},
    },
};

#[derive(Debug, Clone)]
pub struct VerifiedResult {
    pub provider_id: String,
    pub operation_id: String,
    pub operation_type: String,
    pub merchant_ref: String,
    pub amount: i64,
    pub currency: String,
    pub method: String,
    pub authorization_ref: Option<String>,
    pub related_ref: Option<String>,
    pub status: String,
    pub provider_ref: String,
    pub version: i32,
}

impl VerifiedResult {
    pub(crate) fn matches_request(&self, request: &OperationRequest) -> bool {
        self.operation_id == request.operation_id
            && self.operation_type == request.kind
            && self.merchant_ref == request.merchant_ref
            && self.amount == request.amount
            && self.currency == request.currency
            && self.method == request.method
            && self.authorization_ref == request.authorization_ref
            && self.related_ref == request.related_ref
    }

    pub(crate) fn valid_shape(&self, request: &OperationRequest) -> bool {
        let valid_result = match request.kind.as_str() {
            "CHARGE" | "AUTHORIZE" | "CAPTURE" | "VOID" if request.method == "CARD_TEST" => {
                matches!(
                    (self.status.as_str(), self.version),
                    ("SUCCEEDED" | "DECLINED" | "FAILED", 1)
                )
            }
            "CHARGE" | "AUTHORIZE" if request.method != "CARD_TEST" => matches!(
                (self.status.as_str(), self.version),
                ("PENDING", 1) | ("SUCCEEDED" | "FAILED" | "DECLINED", 2)
            ),
            "REFUND" | "SETTLE" | "PAYOUT" => matches!(
                (self.status.as_str(), self.version),
                ("PENDING", 1)
                    | ("SUCCEEDED" | "FAILED" | "DECLINED", 2)
                    | ("SUCCEEDED" | "FAILED" | "DECLINED", 1)
            ),
            _ => false,
        };
        valid_result && self.provider_ref.parse::<Ulid>().is_ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Duplicate,
    Pending,
    Quarantined,
}

struct OperationRow {
    request: OperationRequest,
    status: String,
    provider_ref: Option<String>,
    provider_version: Option<i32>,
}

pub async fn apply_verified_result(
    tx: &mut Transaction<'_, Postgres>,
    result: &VerifiedResult,
) -> Result<ApplyOutcome, CoreRepositoryError> {
    let operation: Option<(
        String,
        serde_json::Value,
        String,
        String,
        Option<String>,
        Option<i32>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT id, request, status, provider_id, provider_ref, provider_version,
                    attempt_id, refund_id, settlement_id, payout_id
             FROM provider_operations WHERE id = $1 FOR UPDATE",
    )
    .bind(&result.operation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_error)?;

    let Some((
        operation_id,
        request_json,
        current_status,
        provider_id,
        current_provider_ref,
        current_provider_version,
        attempt_id,
        refund_id,
        settlement_id,
        payout_id,
    )) = operation
    else {
        return Err(CoreRepositoryError::Unexpected);
    };

    if provider_id != result.provider_id {
        record_reconciliation_case(
            tx,
            &format!("provider_mismatch:{operation_id}"),
            "PROVIDER_MISMATCH",
            "HIGH",
            Some(&result.provider_id),
            None,
            Some("provider_operation"),
            Some(&operation_id),
            json!({"local_provider": provider_id, "reported_provider": result.provider_id}),
        )
        .await?;
        return Ok(ApplyOutcome::Quarantined);
    }

    let request: OperationRequest =
        serde_json::from_value(request_json).map_err(|_| CoreRepositoryError::Unexpected)?;
    if !result.matches_request(&request) {
        record_reconciliation_case(
            tx,
            &format!("operation_mismatch:{operation_id}"),
            "OPERATION_MISMATCH",
            "HIGH",
            Some(&result.provider_id),
            Some(&result.merchant_ref),
            Some("provider_operation"),
            Some(&operation_id),
            json!({
                "local_request": request,
                "reported_status": result.status,
                "reported_amount": result.amount,
                "reported_currency": result.currency,
            }),
        )
        .await?;
        return Ok(ApplyOutcome::Quarantined);
    }
    if !result.valid_shape(&request) {
        record_reconciliation_case(
            tx,
            &format!(
                "invalid_result:{operation_id}:{}:{}",
                result.status, result.version
            ),
            "INVALID_PROVIDER_RESULT",
            "HIGH",
            Some(&result.provider_id),
            Some(&result.merchant_ref),
            Some("provider_operation"),
            Some(&operation_id),
            json!({"status": result.status, "version": result.version}),
        )
        .await?;
        return Ok(ApplyOutcome::Quarantined);
    }

    // Lock the owning aggregate before the provider operation row.
    let mut intent: Option<LockedIntent> = None;
    if let Some(attempt_id) = &attempt_id {
        let intent_id: Option<String> =
            sqlx::query_scalar("SELECT payment_intent_id FROM payment_attempts WHERE id = $1")
                .bind(attempt_id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db_error)?;
        let intent_id = intent_id.ok_or(CoreRepositoryError::Unexpected)?;
        intent = PgPaymentRepository::lock_intent(tx, &request.merchant_ref, &intent_id).await?;
        if intent.is_none() {
            return Err(CoreRepositoryError::Unexpected);
        }
    } else if let Some(refund_id) = &refund_id {
        sqlx::query("SELECT 1 FROM refunds WHERE id = $1 FOR UPDATE")
            .bind(refund_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db_error)?;
    } else if let Some(settlement_id) = &settlement_id {
        sqlx::query("SELECT 1 FROM settlements WHERE id = $1 FOR UPDATE")
            .bind(settlement_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db_error)?;
    } else if let Some(payout_id) = &payout_id {
        sqlx::query("SELECT 1 FROM payouts WHERE id = $1 FOR UPDATE")
            .bind(payout_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db_error)?;
    }

    let current = OperationRow {
        request: request.clone(),
        status: current_status,
        provider_ref: current_provider_ref,
        provider_version: current_provider_version,
    };

    let terminal = matches!(current.status.as_str(), "SUCCEEDED" | "FAILED" | "DECLINED");
    if terminal {
        if current.status == result.status
            && current.provider_ref.as_deref() == Some(result.provider_ref.as_str())
            && current.provider_version == Some(result.version)
        {
            return Ok(ApplyOutcome::Duplicate);
        }
        if result.status == "PENDING" {
            return Ok(ApplyOutcome::Duplicate);
        }
        record_reconciliation_case(
            tx,
            &format!("terminal_conflict:{operation_id}"),
            "PROVIDER_TERMINAL_CONFLICT",
            "HIGH",
            Some(&result.provider_id),
            Some(&request.merchant_ref),
            Some("provider_operation"),
            Some(&operation_id),
            json!({
                "local_status": current.status,
                "local_provider_ref": current.provider_ref,
                "local_provider_version": current.provider_version,
                "reported_status": result.status,
                "reported_provider_ref": result.provider_ref,
                "reported_version": result.version,
            }),
        )
        .await?;
        return Ok(ApplyOutcome::Quarantined);
    }

    if result.status == "PENDING" {
        sqlx::query(
            "UPDATE provider_operations
             SET status = 'PENDING', next_check_at = now() + interval '2 seconds'
             WHERE id = $1",
        )
        .bind(&operation_id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;

        if let (Some(attempt_id), Some(intent)) = (&attempt_id, &intent) {
            PgPaymentRepository::apply_attempt_status(
                tx,
                &intent.id,
                attempt_id,
                intent,
                PaymentAttemptStatus::Unknown,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;
        }
        return Ok(ApplyOutcome::Pending);
    }

    sqlx::query(
        "UPDATE provider_operations
         SET status = $2, provider_ref = $3, provider_version = $4,
             next_check_at = now() + interval '60 seconds'
         WHERE id = $1",
    )
    .bind(&operation_id)
    .bind(&result.status)
    .bind(&result.provider_ref)
    .bind(result.version)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;

    match request.kind.as_str() {
        "CHARGE" | "CAPTURE" | "AUTHORIZE" | "VOID" => {
            let attempt_id = attempt_id
                .as_deref()
                .ok_or(CoreRepositoryError::Unexpected)?;
            let intent = intent.as_ref().ok_or(CoreRepositoryError::Unexpected)?;
            apply_payment_outcome(tx, &request, attempt_id, intent, &operation_id, result).await?;
        }
        "REFUND" => {
            let refund_id = refund_id
                .as_deref()
                .ok_or(CoreRepositoryError::Unexpected)?;
            apply_refund_outcome(tx, refund_id, &current.request, result).await?;
        }
        "SETTLE" => {
            let settlement_id = settlement_id
                .as_deref()
                .ok_or(CoreRepositoryError::Unexpected)?;
            apply_settlement_outcome(tx, settlement_id, result).await?;
        }
        "PAYOUT" => {
            let payout_id = payout_id
                .as_deref()
                .ok_or(CoreRepositoryError::Unexpected)?;
            apply_payout_outcome(tx, payout_id, &current.request, result).await?;
        }
        _ => return Err(CoreRepositoryError::Unexpected),
    }

    Ok(ApplyOutcome::Applied)
}

async fn apply_payment_outcome(
    tx: &mut Transaction<'_, Postgres>,
    request: &OperationRequest,
    attempt_id: &str,
    intent: &LockedIntent,
    operation_id: &str,
    result: &VerifiedResult,
) -> Result<(), CoreRepositoryError> {
    let success = result.status == "SUCCEEDED";
    match request.kind.as_str() {
        "CHARGE" | "CAPTURE" if success => {
            PgPaymentRepository::apply_attempt_status(
                tx,
                &intent.id,
                attempt_id,
                intent,
                PaymentAttemptStatus::Captured,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;

            let (intent_id, merchant_id, amount, currency, version): (String, String, i64, String, i32) =
                sqlx::query_as(
                    "SELECT id, merchant_id, amount, currency, version FROM payment_intents WHERE id = $1",
                )
                .bind(&intent.id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;

            sqlx::query(
                "INSERT INTO capture_allocations
                 (id, payment_intent_id, merchant_id, provider_id, attempt_id, gross_amount)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (payment_intent_id) DO NOTHING",
            )
            .bind(Ulid::generate().to_string())
            .bind(&intent_id)
            .bind(&merchant_id)
            .bind(&result.provider_id)
            .bind(attempt_id)
            .bind(amount)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;

            let accounts = ensure_merchant_accounts(tx, &merchant_id).await?;
            let clearing = clearing_account(tx, &result.provider_id).await?;
            post_journal(
                tx,
                "PAYMENT_ATTEMPT",
                attempt_id,
                "CAPTURE",
                &currency,
                &[
                    PostingLine {
                        account_id: clearing,
                        direction: Direction::Debit,
                        amount,
                    },
                    PostingLine {
                        account_id: accounts.pending,
                        direction: Direction::Credit,
                        amount,
                    },
                ],
            )
            .await?;

            append_outbox(
                tx,
                &merchant_id,
                "payment_intent",
                &intent_id,
                version,
                "payment.succeeded",
                json!({
                    "payment_id": intent_id,
                    "attempt_id": attempt_id,
                    "operation_id": operation_id,
                    "amount": amount,
                    "currency": currency,
                    "status": "SUCCEEDED",
                }),
            )
            .await?;
        }
        "CHARGE" | "CAPTURE" => {
            if request.kind == "CAPTURE" {
                // A definitive capture failure leaves the live authorization intact.
                sqlx::query(
                    "UPDATE payment_attempts SET status = 'AUTHORIZED', updated_at = now() WHERE id = $1",
                )
                .bind(attempt_id)
                .execute(&mut **tx)
                .await
                .map_err(db_error)?;
                let (merchant_id, version): (String, i32) = sqlx::query_as(
                    "UPDATE payment_intents
                     SET status = 'AUTHORIZED', version = version + 1
                     WHERE id = $1
                     RETURNING merchant_id, version",
                )
                .bind(&intent.id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
                append_outbox(
                    tx,
                    &merchant_id,
                    "payment_intent",
                    &intent.id,
                    version,
                    "payment.attempt_declined",
                    json!({
                        "payment_id": intent.id,
                        "attempt_id": attempt_id,
                        "operation_id": operation_id,
                        "reason": result.status,
                        "status": "AUTHORIZED",
                    }),
                )
                .await?;
                if intent.requested_closure()?.is_some() {
                    let refreshed =
                        PgPaymentRepository::lock_intent(tx, &request.merchant_ref, &intent.id)
                            .await?
                            .ok_or(CoreRepositoryError::Unexpected)?;
                    PgProviderJobs::enqueue_follow_up(tx, &intent.id, &refreshed, "VOID").await?;
                }
                return Ok(());
            }
            PgPaymentRepository::apply_attempt_status(
                tx,
                &intent.id,
                attempt_id,
                intent,
                PaymentAttemptStatus::Declined,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;
            let (merchant_id, amount, currency, status, version): (String, i64, String, String, i32) =
                sqlx::query_as(
                    "SELECT merchant_id, amount, currency, status, version FROM payment_intents WHERE id = $1",
                )
                .bind(&intent.id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
            append_outbox(
                tx,
                &merchant_id,
                "payment_intent",
                &intent.id,
                version,
                "payment.attempt_declined",
                json!({
                    "payment_id": intent.id,
                    "attempt_id": attempt_id,
                    "operation_id": operation_id,
                    "amount": amount,
                    "currency": currency,
                    "status": status,
                    "reason": result.status,
                }),
            )
            .await?;
            emit_closure_event_if_needed(tx, &intent.id, &merchant_id, version, &status).await?;
        }
        "AUTHORIZE" if success => {
            PgPaymentRepository::apply_attempt_status(
                tx,
                &intent.id,
                attempt_id,
                intent,
                PaymentAttemptStatus::Authorized,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;
            let (merchant_id, amount, currency, version): (String, i64, String, i32) =
                sqlx::query_as(
                    "SELECT merchant_id, amount, currency, version FROM payment_intents WHERE id = $1",
                )
                .bind(&intent.id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
            append_outbox(
                tx,
                &merchant_id,
                "payment_intent",
                &intent.id,
                version,
                "payment.authorized",
                json!({
                    "payment_id": intent.id,
                    "attempt_id": attempt_id,
                    "operation_id": operation_id,
                    "amount": amount,
                    "currency": currency,
                    "status": "AUTHORIZED",
                }),
            )
            .await?;
            if intent.requested_closure()?.is_some() {
                let refreshed =
                    PgPaymentRepository::lock_intent(tx, &request.merchant_ref, &intent.id)
                        .await?
                        .ok_or(CoreRepositoryError::Unexpected)?;
                PgProviderJobs::enqueue_follow_up(tx, &intent.id, &refreshed, "VOID").await?;
            }
        }
        "AUTHORIZE" => {
            PgPaymentRepository::apply_attempt_status(
                tx,
                &intent.id,
                attempt_id,
                intent,
                PaymentAttemptStatus::Declined,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;
            let (merchant_id, amount, currency, status, version): (String, i64, String, String, i32) =
                sqlx::query_as(
                    "SELECT merchant_id, amount, currency, status, version FROM payment_intents WHERE id = $1",
                )
                .bind(&intent.id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
            append_outbox(
                tx,
                &merchant_id,
                "payment_intent",
                &intent.id,
                version,
                "payment.attempt_declined",
                json!({
                    "payment_id": intent.id,
                    "attempt_id": attempt_id,
                    "operation_id": operation_id,
                    "amount": amount,
                    "currency": currency,
                    "status": status,
                    "reason": result.status,
                }),
            )
            .await?;
            emit_closure_event_if_needed(tx, &intent.id, &merchant_id, version, &status).await?;
        }
        "VOID" if success => {
            PgPaymentRepository::apply_attempt_status(
                tx,
                &intent.id,
                attempt_id,
                intent,
                PaymentAttemptStatus::Voided,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;
            let (merchant_id, amount, currency, status, version): (String, i64, String, String, i32) =
                sqlx::query_as(
                    "SELECT merchant_id, amount, currency, status, version FROM payment_intents WHERE id = $1",
                )
                .bind(&intent.id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
            emit_closure_event_if_needed(tx, &intent.id, &merchant_id, version, &status).await?;
            if status == PaymentStatus::RequiresPayment.as_str() {
                // Nothing else to publish for a released authorization.
                let _ = (amount, currency);
            }
        }
        "VOID" => {
            // Void failure leaves the live authorization intact.
            sqlx::query(
                "UPDATE payment_attempts SET status = 'AUTHORIZED', updated_at = now() WHERE id = $1",
            )
            .bind(attempt_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
            sqlx::query(
                "UPDATE payment_intents SET status = 'AUTHORIZED', version = version + 1 WHERE id = $1",
            )
            .bind(&intent.id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        }
        _ => return Err(CoreRepositoryError::Unexpected),
    }
    Ok(())
}

async fn emit_closure_event_if_needed(
    tx: &mut Transaction<'_, Postgres>,
    intent_id: &str,
    merchant_id: &str,
    version: i32,
    status: &str,
) -> Result<(), CoreRepositoryError> {
    let event_type = match status {
        "CANCELED" => "payment.canceled",
        "EXPIRED" => "payment.expired",
        _ => return Ok(()),
    };
    append_outbox(
        tx,
        merchant_id,
        "payment_intent",
        intent_id,
        version,
        event_type,
        json!({"payment_id": intent_id, "status": status}),
    )
    .await?;
    Ok(())
}

async fn apply_refund_outcome(
    tx: &mut Transaction<'_, Postgres>,
    refund_id: &str,
    request: &OperationRequest,
    result: &VerifiedResult,
) -> Result<(), CoreRepositoryError> {
    let (merchant_id, payment_id, amount, currency, status, funding_bucket, allocation_id):
        (String, String, i64, String, String, String, String) = sqlx::query_as(
            "SELECT merchant_id, payment_intent_id, amount, currency, status, funding_bucket, capture_allocation_id
             FROM refunds WHERE id = $1 FOR UPDATE",
        )
        .bind(refund_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db_error)?;

    if matches!(status.as_str(), "SUCCEEDED" | "FAILED") {
        return Ok(());
    }
    if request.kind != "REFUND" {
        return Err(CoreRepositoryError::Unexpected);
    }

    let accounts = ensure_merchant_accounts(tx, &merchant_id).await?;
    if result.status == "SUCCEEDED" {
        let clearing = clearing_account(tx, &result.provider_id).await?;
        let platform = ensure_platform_accounts(tx).await?;
        let counter_account = if funding_bucket == "PRE_SETTLEMENT" {
            clearing
        } else {
            platform.sandbox_cash
        };
        post_journal(
            tx,
            "REFUND",
            refund_id,
            "CONFIRM",
            &currency,
            &[
                PostingLine {
                    account_id: accounts.refund_reserved.clone(),
                    direction: Direction::Debit,
                    amount,
                },
                PostingLine {
                    account_id: counter_account,
                    direction: Direction::Credit,
                    amount,
                },
            ],
        )
        .await?;

        if funding_bucket == "PRE_SETTLEMENT" {
            sqlx::query(
                "UPDATE capture_allocations
                 SET pending_reserved = pending_reserved - $2,
                     refunded_before_settlement = refunded_before_settlement + $2
                 WHERE id = $1",
            )
            .bind(&allocation_id)
            .bind(amount)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        }

        sqlx::query("UPDATE refunds SET status = 'SUCCEEDED', updated_at = now() WHERE id = $1")
            .bind(refund_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;

        append_outbox(
            tx,
            &merchant_id,
            "refund",
            refund_id,
            2,
            "refund.succeeded",
            json!({
                "refund_id": refund_id,
                "payment_id": payment_id,
                "amount": amount,
                "currency": currency,
                "status": "SUCCEEDED",
            }),
        )
        .await?;
    } else {
        let credit_account = if funding_bucket == "PRE_SETTLEMENT" {
            accounts.pending.clone()
        } else {
            accounts.available.clone()
        };
        post_journal(
            tx,
            "REFUND",
            refund_id,
            "RELEASE",
            &currency,
            &[
                PostingLine {
                    account_id: accounts.refund_reserved.clone(),
                    direction: Direction::Debit,
                    amount,
                },
                PostingLine {
                    account_id: credit_account,
                    direction: Direction::Credit,
                    amount,
                },
            ],
        )
        .await?;

        if funding_bucket == "PRE_SETTLEMENT" {
            sqlx::query(
                "UPDATE capture_allocations
                 SET pending_reserved = pending_reserved - $2
                 WHERE id = $1",
            )
            .bind(&allocation_id)
            .bind(amount)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        }

        sqlx::query("UPDATE refunds SET status = 'FAILED', updated_at = now() WHERE id = $1")
            .bind(refund_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;

        append_outbox(
            tx,
            &merchant_id,
            "refund",
            refund_id,
            2,
            "refund.failed",
            json!({
                "refund_id": refund_id,
                "payment_id": payment_id,
                "amount": amount,
                "currency": currency,
                "status": "FAILED",
            }),
        )
        .await?;
    }
    Ok(())
}

async fn apply_settlement_outcome(
    tx: &mut Transaction<'_, Postgres>,
    settlement_id: &str,
    result: &VerifiedResult,
) -> Result<(), CoreRepositoryError> {
    let (merchant_id, provider_id, currency, eligible_amount, fee_amount, net_amount, status): (
        String,
        String,
        String,
        i64,
        i64,
        i64,
        String,
    ) = sqlx::query_as(
        "SELECT merchant_id, provider_id, currency, eligible_amount, fee_amount, net_amount, status
             FROM settlements WHERE id = $1 FOR UPDATE",
    )
    .bind(settlement_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if matches!(status.as_str(), "SUCCEEDED" | "FAILED") {
        return Ok(());
    }
    if result.status == "SUCCEEDED" {
        let accounts = ensure_merchant_accounts(tx, &merchant_id).await?;
        let platform = ensure_platform_accounts(tx).await?;
        let clearing = clearing_account(tx, &provider_id).await?;

        post_journal(
            tx,
            "SETTLEMENT",
            settlement_id,
            "FUNDS",
            &currency,
            &[
                PostingLine {
                    account_id: platform.sandbox_cash.clone(),
                    direction: Direction::Debit,
                    amount: eligible_amount,
                },
                PostingLine {
                    account_id: clearing,
                    direction: Direction::Credit,
                    amount: eligible_amount,
                },
            ],
        )
        .await?;
        post_journal(
            tx,
            "SETTLEMENT",
            settlement_id,
            "ALLOCATE",
            &currency,
            &[
                PostingLine {
                    account_id: accounts.pending.clone(),
                    direction: Direction::Debit,
                    amount: net_amount,
                },
                PostingLine {
                    account_id: accounts.available.clone(),
                    direction: Direction::Credit,
                    amount: net_amount,
                },
            ],
        )
        .await?;
        if fee_amount > 0 {
            post_journal(
                tx,
                "SETTLEMENT",
                settlement_id,
                "FEE",
                &currency,
                &[
                    PostingLine {
                        account_id: accounts.pending.clone(),
                        direction: Direction::Debit,
                        amount: fee_amount,
                    },
                    PostingLine {
                        account_id: platform.fee_revenue.clone(),
                        direction: Direction::Credit,
                        amount: fee_amount,
                    },
                ],
            )
            .await?;
        }

        sqlx::query(
            "UPDATE settlements SET status = 'SUCCEEDED', updated_at = now() WHERE id = $1",
        )
        .bind(settlement_id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;

        let items: Vec<(String, i64, i64, i64)> = sqlx::query_as(
            "SELECT capture_id, eligible_amount, fee_amount, net_amount
             FROM settlement_items WHERE settlement_id = $1 AND NOT released",
        )
        .bind(settlement_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?;
        for (capture_id, item_eligible, item_fee, item_net) in items {
            sqlx::query(
                "UPDATE capture_allocations
                 SET settlement_state = 'SETTLED', settlement_id = $2,
                     settled_amount = $3, fee_amount = $4, net_amount = $5
                 WHERE id = $1",
            )
            .bind(&capture_id)
            .bind(settlement_id)
            .bind(item_eligible)
            .bind(item_fee)
            .bind(item_net)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        }

        append_outbox(
            tx,
            &merchant_id,
            "settlement",
            settlement_id,
            1,
            "settlement.succeeded",
            json!({
                "settlement_id": settlement_id,
                "merchant_id": merchant_id,
                "provider_id": provider_id,
                "eligible_amount": eligible_amount,
                "fee_amount": fee_amount,
                "net_amount": net_amount,
                "currency": currency,
                "status": "SUCCEEDED",
            }),
        )
        .await?;
    } else {
        sqlx::query("UPDATE settlements SET status = 'FAILED', updated_at = now() WHERE id = $1")
            .bind(settlement_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        let capture_ids: Vec<String> = sqlx::query_scalar(
            "UPDATE settlement_items SET released = true
             WHERE settlement_id = $1 RETURNING capture_id",
        )
        .bind(settlement_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db_error)?;
        for capture_id in capture_ids {
            sqlx::query(
                "UPDATE capture_allocations
                 SET settlement_state = 'PENDING', settlement_id = NULL
                 WHERE id = $1 AND settlement_id = $2",
            )
            .bind(&capture_id)
            .bind(settlement_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        }
        record_audit(
            tx,
            "SYSTEM",
            None,
            "settlement.failed",
            Some("settlement"),
            Some(settlement_id),
            None,
            json!({"provider_id": provider_id, "status": result.status}),
        )
        .await?;
    }
    Ok(())
}

async fn apply_payout_outcome(
    tx: &mut Transaction<'_, Postgres>,
    payout_id: &str,
    _request: &OperationRequest,
    result: &VerifiedResult,
) -> Result<(), CoreRepositoryError> {
    let (merchant_id, amount, currency, status): (String, i64, String, String) = sqlx::query_as(
        "SELECT merchant_id, amount, currency, status FROM payouts WHERE id = $1 FOR UPDATE",
    )
    .bind(payout_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if matches!(status.as_str(), "SUCCEEDED" | "FAILED") {
        return Ok(());
    }

    let accounts = ensure_merchant_accounts(tx, &merchant_id).await?;
    if result.status == "SUCCEEDED" {
        let platform = ensure_platform_accounts(tx).await?;
        post_journal(
            tx,
            "PAYOUT",
            payout_id,
            "CONFIRM",
            &currency,
            &[
                PostingLine {
                    account_id: accounts.payout_reserved.clone(),
                    direction: Direction::Debit,
                    amount,
                },
                PostingLine {
                    account_id: platform.sandbox_cash,
                    direction: Direction::Credit,
                    amount,
                },
            ],
        )
        .await?;
        sqlx::query("UPDATE payouts SET status = 'SUCCEEDED', updated_at = now() WHERE id = $1")
            .bind(payout_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        append_outbox(
            tx,
            &merchant_id,
            "payout",
            payout_id,
            2,
            "payout.succeeded",
            json!({
                "payout_id": payout_id,
                "merchant_id": merchant_id,
                "amount": amount,
                "currency": currency,
                "status": "SUCCEEDED",
            }),
        )
        .await?;
    } else {
        post_journal(
            tx,
            "PAYOUT",
            payout_id,
            "RELEASE",
            &currency,
            &[
                PostingLine {
                    account_id: accounts.payout_reserved.clone(),
                    direction: Direction::Debit,
                    amount,
                },
                PostingLine {
                    account_id: accounts.available.clone(),
                    direction: Direction::Credit,
                    amount,
                },
            ],
        )
        .await?;
        sqlx::query("UPDATE payouts SET status = 'FAILED', updated_at = now() WHERE id = $1")
            .bind(payout_id)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        append_outbox(
            tx,
            &merchant_id,
            "payout",
            payout_id,
            2,
            "payout.failed",
            json!({
                "payout_id": payout_id,
                "merchant_id": merchant_id,
                "amount": amount,
                "currency": currency,
                "status": "FAILED",
            }),
        )
        .await?;
    }
    Ok(())
}

pub async fn record_reconciliation_case(
    tx: &mut Transaction<'_, Postgres>,
    case_key: &str,
    case_type: &str,
    severity: &str,
    provider_id: Option<&str>,
    merchant_id: Option<&str>,
    entity_type: Option<&str>,
    entity_id: Option<&str>,
    evidence: serde_json::Value,
) -> Result<(), CoreRepositoryError> {
    sqlx::query(
        "INSERT INTO reconciliation_cases
         (id, case_key, case_type, severity, provider_id, merchant_id, entity_type, entity_id, evidence, last_checked_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now())
         ON CONFLICT (case_key) DO UPDATE
         SET evidence = EXCLUDED.evidence, updated_at = now(), last_checked_at = now()",
    )
    .bind(Ulid::generate().to_string())
    .bind(case_key)
    .bind(case_type)
    .bind(severity)
    .bind(provider_id)
    .bind(merchant_id)
    .bind(entity_type)
    .bind(entity_id)
    .bind(evidence)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(())
}
