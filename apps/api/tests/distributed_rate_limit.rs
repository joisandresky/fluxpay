use fluxpay_api::handlers::rate_limit::check_distributed_limit;
use sqlx::PgPool;

#[sqlx::test(migrations = "../../migrations")]
async fn postgres_fixed_window_is_shared_across_callers(pool: PgPool) {
    assert!(
        check_distributed_limit(&pool, "auth:token-a", 2)
            .await
            .unwrap()
    );
    assert!(
        check_distributed_limit(&pool, "auth:token-a", 2)
            .await
            .unwrap()
    );
    assert!(
        !check_distributed_limit(&pool, "auth:token-a", 2)
            .await
            .unwrap()
    );
    assert!(
        check_distributed_limit(&pool, "auth:token-b", 2)
            .await
            .unwrap()
    );

    let count: i32 = sqlx::query_scalar(
        "SELECT count FROM rate_limit_windows WHERE bucket_key = 'auth:token-a'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 3);
}
