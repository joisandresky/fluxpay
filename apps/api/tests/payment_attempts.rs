use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::payment_repo::PaymentRepository},
    domain::payment::{PaymentAttemptStatus, PaymentClosure},
};
use fluxpay_infra::repositories::pg_payment_repo::PgPaymentRepository;
use sqlx::PgPool;

async fn fixture(pool: &PgPool) -> PgPaymentRepository {
    sqlx::raw_sql(
        "INSERT INTO merchants (id, name, email) VALUES
           ('a', 'Shop A', 'a@example.test'), ('b', 'Shop B', 'b@example.test');
         INSERT INTO payment_intents
           (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES
           ('intent', 'a', 'order', 1000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT', 1, now() + interval '1 hour');",
    )
    .execute(pool)
    .await
    .unwrap();
    PgPaymentRepository::new(pool.clone(), [42; 32])
}

async fn assert_intent(repo: &PgPaymentRepository, status: &str, version: i32) {
    let intent = repo.find("a", "intent").await.unwrap().unwrap();
    assert_eq!((intent.status.as_str(), intent.version), (status, version));
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_active_attempt_and_late_capture_after_timeout(pool: PgPool) {
    use PaymentAttemptStatus::*;

    let repo = fixture(&pool).await;

    let (left, right) = tokio::join!(
        repo.start_attempt("a", "intent"),
        repo.start_attempt("a", "intent")
    );
    let attempt = match (left, right) {
        (Ok(Some(id)), Err(CoreRepositoryError::Conflict))
        | (Err(CoreRepositoryError::Conflict), Ok(Some(id))) => id,
        other => panic!("expected one accepted attempt, got {other:?}"),
    };
    assert_intent(&repo, "PROCESSING", 2).await;

    assert!(repo.start_attempt("b", "intent").await.unwrap().is_none());
    assert!(
        repo.record_attempt_status("b", "intent", &attempt, Captured)
            .await
            .unwrap()
            .is_none()
    );
    repo.record_attempt_status("a", "intent", &attempt, Declined)
        .await
        .unwrap()
        .unwrap();
    assert_intent(&repo, "REQUIRES_PAYMENT", 3).await;

    let retry = repo.start_attempt("a", "intent").await.unwrap().unwrap();
    repo.record_attempt_status("a", "intent", &retry, Unknown)
        .await
        .unwrap()
        .unwrap();

    let attempt_status: String =
        sqlx::query_scalar("SELECT status FROM payment_attempts WHERE id = $1")
            .bind(&retry)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(attempt_status, "UNKNOWN");
    assert_intent(&repo, "PROCESSING", 4).await;
    assert!(matches!(
        repo.start_attempt("a", "intent").await,
        Err(CoreRepositoryError::Conflict)
    ));
    let error = sqlx::query(
        "INSERT INTO payment_attempts (id, payment_intent_id, status)
         VALUES ('competing', 'intent', 'CREATED')",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("payment_attempts_one_active_idx")
    );

    repo.request_closure("a", "intent", PaymentClosure::Cancel)
        .await
        .unwrap()
        .unwrap();
    assert_intent(&repo, "PROCESSING", 4).await;
    for _ in 0..2 {
        repo.record_attempt_status("a", "intent", &retry, Captured)
            .await
            .unwrap()
            .unwrap();
    }
    assert!(matches!(
        repo.record_attempt_status("a", "intent", &retry, Declined)
            .await,
        Err(CoreRepositoryError::Conflict)
    ));
    assert!(matches!(
        repo.record_attempt_status("a", "intent", &attempt, Captured)
            .await,
        Err(CoreRepositoryError::Conflict)
    ));
    let error = sqlx::query(
        "INSERT INTO payment_attempts (id, payment_intent_id, status)
         VALUES ('duplicate-capture', 'intent', 'CAPTURED')",
    )
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("payment_attempts_one_captured_idx")
    );
    assert_intent(&repo, "SUCCEEDED", 5).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn expired_unknown_attempt_waits_for_definitive_outcome(pool: PgPool) {
    let repo = fixture(&pool).await;
    let attempt = repo.start_attempt("a", "intent").await.unwrap().unwrap();
    repo.record_attempt_status("a", "intent", &attempt, PaymentAttemptStatus::Unknown)
        .await
        .unwrap()
        .unwrap();
    sqlx::query("UPDATE payment_intents SET expires_at = now() WHERE id = 'intent'")
        .execute(&pool)
        .await
        .unwrap();
    repo.request_closure("a", "intent", PaymentClosure::Expire)
        .await
        .unwrap()
        .unwrap();
    assert_intent(&repo, "PROCESSING", 2).await;
    repo.record_attempt_status("a", "intent", &attempt, PaymentAttemptStatus::Declined)
        .await
        .unwrap()
        .unwrap();
    assert_intent(&repo, "EXPIRED", 3).await;
    assert!(matches!(
        repo.start_attempt("a", "intent").await,
        Err(CoreRepositoryError::Conflict)
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn rolls_back_attempt_update_when_intent_update_fails(pool: PgPool) {
    use PaymentAttemptStatus::*;

    let repo = fixture(&pool).await;
    let attempt = repo.start_attempt("a", "intent").await.unwrap().unwrap();
    repo.record_attempt_status("a", "intent", &attempt, Authorized)
        .await
        .unwrap()
        .unwrap();
    assert_intent(&repo, "AUTHORIZED", 3).await;

    sqlx::query("ALTER TABLE payment_intents ADD CHECK (status <> 'SUCCEEDED')")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        repo.record_attempt_status("a", "intent", &attempt, Captured)
            .await,
        Err(CoreRepositoryError::Unexpected)
    ));
    assert_intent(&repo, "AUTHORIZED", 3).await;
    let status: String = sqlx::query_scalar("SELECT status FROM payment_attempts WHERE id = $1")
        .bind(&attempt)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "AUTHORIZED");

    repo.request_closure("a", "intent", PaymentClosure::Cancel)
        .await
        .unwrap()
        .unwrap();
    repo.record_attempt_status("a", "intent", &attempt, Voided)
        .await
        .unwrap()
        .unwrap();
    assert_intent(&repo, "CANCELED", 4).await;
}
